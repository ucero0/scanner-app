//! What the app needs from a scanner model. Everything that is true for one
//! model only stays behind these traits.

use std::ops::RangeInclusive;

use calibration::{CalibrationError, ColorCalibration, LaserLines, StereoCalibration};

use crate::usb::{FoundScanner, UsbId};
use crate::{
    Button, CalibrationFiles, CommandError, ConnectError, DepthFrame, DepthSize, FrameSizeError,
    FullFieldBrightness, LaserPattern, LaserSetup, Photo, RawFrame, ReadError, StereoFrame,
    Surface, Temperatures, VideoCamera, VideoFormat,
};

/// A registered model. The list is in [`crate::MODELS`].
pub type Model = &'static dyn ScannerModel;

/// One kind of scanner. It knows how to connect to it and how to read what it
/// sends, but holds no connection itself.
pub trait ScannerModel: Sync {
    /// Written in recordings, so it must never change.
    fn id(&self) -> &'static str;
    /// For the user.
    fn name(&self) -> &'static str;
    fn usb_id(&self) -> UsbId;
    /// Opens the command channel. This must not change anything on the scanner.
    fn open(&self, found: &FoundScanner) -> Result<Box<dyn Scanner>, ConnectError>;

    /// The two infrared cameras, delivered as one image.
    fn stereo_camera(&self) -> VideoCamera;
    /// Whether this video format carries [`StereoFrame`]s.
    fn is_stereo_format(&self, format: &VideoFormat) -> bool;
    fn stereo_frame<'a>(&self, raw: &'a RawFrame) -> Result<StereoFrame<'a>, FrameSizeError>;
    /// Two images that were saved one by one, as for a calibration board.
    fn stereo_images<'a>(
        &self,
        left: &'a [u8],
        right: &'a [u8],
    ) -> Result<StereoFrame<'a>, FrameSizeError>;
    /// Follows the buttons of one camera session.
    fn button_watcher(&self) -> Box<dyn ButtonWatcher>;

    /// Names of the files with this part of the calibration.
    fn file_names(&self, part: CalibrationPart) -> Vec<&'static str>;
    fn stereo_calibration(
        &self,
        files: &CalibrationFiles,
    ) -> Result<StereoCalibration, CalibrationError>;
    fn laser_lines(&self, files: &CalibrationFiles) -> Result<LaserLines, CalibrationError>;
    /// The scanner's temperature during calibration, in degrees Celsius.
    fn calibration_temperature(&self, files: &CalibrationFiles) -> Result<f64, CalibrationError>;
    /// Where a copy of the calibration has board images of the single line.
    fn single_line_images(&self) -> &'static str;

    /// The last pattern chosen by commands that were saved as text.
    fn sent_pattern(&self, sent: &[String]) -> Option<LaserPattern>;
    /// The laser brightness to start with.
    fn brightness(&self, surface: Surface) -> u32;
    /// Laser brightness goes from 1 to this.
    fn brightest(&self) -> u32;
    fn working_distance(&self) -> WorkingDistance;

    /// `None` if the scanner can't do it.
    fn full_field(&self) -> Option<&'static dyn FullField>;
}

/// Depth images that the scanner calculates itself, and photos for colour.
pub trait FullField: Sync {
    /// Whether this format of the stereo camera carries [`DepthFrame`]s.
    fn is_depth_format(&self, size: DepthSize, format: &VideoFormat) -> bool;
    fn depth_frame<'a>(
        &self,
        size: DepthSize,
        raw: &'a RawFrame,
    ) -> Result<DepthFrame<'a>, FrameSizeError>;
    fn color_camera(&self) -> VideoCamera;
    fn is_photo_format(&self, format: &VideoFormat) -> bool;
    fn photo(&self, raw: &RawFrame) -> Result<Photo, FrameSizeError>;
    fn color_calibration(
        &self,
        files: &CalibrationFiles,
    ) -> Result<ColorCalibration, CalibrationError>;
}

/// An open command channel. Nothing changes on the scanner until its light is
/// started.
pub trait Scanner: Send {
    fn model(&self) -> Model;
    fn serial(&self) -> &str;
    fn read_calibration(&self, parts: &[CalibrationPart]) -> Result<CalibrationFiles, ReadError>;
    fn temperatures(&self) -> Result<Temperatures, ReadError>;
    /// **Turns the laser on.** Start the stereo video first.
    fn start_laser(
        self: Box<Self>,
        setup: LaserSetup,
    ) -> Result<Box<dyn ScannerLight>, CommandError>;
    /// **Turns the light on** for [`FullField`]. Start the depth video first.
    fn start_full_field(
        self: Box<Self>,
        size: DepthSize,
        brightness: FullFieldBrightness,
    ) -> Result<Box<dyn ScannerLight>, CommandError>;
    /// Sends nothing yet. For a laser that is only switched off, because opening
    /// the camera lit it.
    fn light_without_setup(self: Box<Self>) -> Box<dyn ScannerLight>;
}

/// The scanner's light with its settings. **Dropping it must turn the light
/// off**, also after a start that failed halfway.
pub trait ScannerLight: Send {
    /// Switches only the light. The other settings stay as they are.
    fn set_power(&mut self, is_on: bool) -> Result<(), CommandError>;
    /// Switches the other lights, such as the ones for the markers.
    fn set_lamp(&mut self, is_on: bool) -> Result<(), CommandError>;
    /// Changes the running laser, from 1 to [`ScannerModel::brightest`].
    fn set_brightness(&mut self, level: u32) -> Result<(), CommandError>;
    /// Asks for one [`DepthSize::Full`] frame.
    fn take_shot(&mut self) -> Result<(), CommandError>;
    /// Every command sent so far, to keep with a recording.
    fn sent(&self) -> Vec<String>;
}

/// Finds new presses in the frames of one camera session.
pub trait ButtonWatcher: Send {
    /// Call it with every frame, in order. Presses from before the first one
    /// don't count.
    fn new_press(&mut self, raw: &RawFrame) -> Option<Button>;
}

/// The calibration files, by what they are needed for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalibrationPart {
    /// The two infrared cameras. Everything needs it.
    Stereo,
    /// Where each laser line of a pattern with many lines shines.
    LaserLines,
    /// The colour camera.
    Color,
    /// The temperature during calibration. A scanner may not have it.
    Temperature,
}

/// Distances from the cameras in millimetres.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkingDistance {
    /// Where the scanner is meant to be used.
    pub range: RangeInclusive<f64>,
    /// Points scatter clearly more beyond this.
    pub precise_to: f64,
}

impl dyn ScannerModel {
    /// Connects to the first scanner of this model.
    pub fn connect(&self) -> Result<Box<dyn Scanner>, ConnectError> {
        let found = crate::find_scanners()?;
        let mine = found.iter().find(|f| f.model.id() == self.id());
        let not_connected = || ConnectError::NotConnected(self.name().to_owned());
        self.open(mine.ok_or_else(not_connected)?)
    }

    /// Collects calibration files from a recording or a folder. `read` gets the
    /// name of each.
    pub fn collect_files<E>(
        &self,
        parts: &[CalibrationPart],
        read: impl Fn(&'static str) -> Result<Vec<u8>, E>,
    ) -> Result<CalibrationFiles, E> {
        let names = parts.iter().flat_map(|&part| self.file_names(part));
        names.map(|name| Ok((name, read(name)?))).collect()
    }
}
