//! A made-up scanner for tests. It shows that nothing outside the `device`
//! crate depends on the image size, byte layout or files of a real one.

use std::ops::Range;

use calibration::{CalibrationError, LaserLines, StereoCalibration};

use crate::{
    Button, ButtonWatcher, CalibrationFiles, CalibrationPart, ConnectError, FoundScanner,
    FrameSizeError, FullField, LaserPattern, Model, RawFrame, Scanner, ScannerModel, Scanners,
    StereoFrame, Surface, UsbId, Video, VideoCamera, VideoError, VideoFormat, WorkingDistance,
};

pub const SIZE: [usize; 2] = [1280, 960];
const PIXELS: usize = SIZE[0] * SIZE[1];

pub struct OtherScanner;

/// Recordings without a name are from this scanner too.
pub fn recorded_model(id: Option<&str>) -> Option<Model> {
    let is_known = id.is_none_or(|id| id == OtherScanner.id());
    is_known.then_some(&OtherScanner)
}

/// One frame: the right image comes first, and no data covers any pixel.
pub fn join(left: Vec<u8>, right: Vec<u8>) -> Vec<u8> {
    [right, left].concat()
}

struct NoButtons;

impl ButtonWatcher for NoButtons {
    fn new_press(&mut self, _: &RawFrame) -> Option<Button> {
        None
    }
}

fn part(data: &[u8], range: Range<usize>) -> Result<&[u8], FrameSizeError> {
    data.get(range).ok_or(FrameSizeError {
        expected: 2 * PIXELS,
        actual: data.len(),
    })
}

impl ScannerModel for OtherScanner {
    fn id(&self) -> &'static str {
        "other"
    }

    fn name(&self) -> &'static str {
        "Other scanner"
    }

    fn usb_id(&self) -> UsbId {
        UsbId {
            vendor: 1,
            product: 2,
        }
    }

    fn open(&self, _: &FoundScanner) -> Result<Box<dyn Scanner>, ConnectError> {
        Err(ConnectError::NotConnected(self.name().to_owned()))
    }

    fn stereo_camera(&self) -> VideoCamera {
        VideoCamera {
            name: "Stereo",
            usb_id: self.usb_id(),
            interface: 0,
            rivals: &[],
        }
    }

    fn is_stereo_format(&self, format: &VideoFormat) -> bool {
        [format.width as usize, format.height as usize] == SIZE
    }

    fn stereo_frame<'a>(&self, raw: &'a RawFrame) -> Result<StereoFrame<'a>, FrameSizeError> {
        let right = part(&raw.data, 0..PIXELS)?;
        self.stereo_images(part(&raw.data, PIXELS..2 * PIXELS)?, right)
    }

    fn stereo_images<'a>(
        &self,
        left: &'a [u8],
        right: &'a [u8],
    ) -> Result<StereoFrame<'a>, FrameSizeError> {
        Ok(StereoFrame {
            left,
            right,
            width: SIZE[0],
            header: &[],
            direction: 0,
            timestamp_ms: 0,
            counter: 0,
        })
    }

    fn button_watcher(&self) -> Box<dyn ButtonWatcher> {
        Box::new(NoButtons)
    }

    fn file_names(&self, part: CalibrationPart) -> Vec<&'static str> {
        match part {
            CalibrationPart::Stereo => vec!["cameras.txt"],
            CalibrationPart::LaserLines => vec!["lines.txt"],
            CalibrationPart::Color | CalibrationPart::Temperature => Vec::new(),
        }
    }

    fn stereo_calibration(
        &self,
        files: &CalibrationFiles,
    ) -> Result<StereoCalibration, CalibrationError> {
        let file = files.get("cameras.txt")?;
        StereoCalibration::from_yaml(str::from_utf8(file).map_err(|_| CalibrationError::NotText)?)
    }

    fn laser_lines(&self, _: &CalibrationFiles) -> Result<LaserLines, CalibrationError> {
        Err(CalibrationError::Missing("laser lines"))
    }

    fn calibration_temperature(&self, _: &CalibrationFiles) -> Result<f64, CalibrationError> {
        Err(CalibrationError::Missing("temperature"))
    }

    fn single_line_images(&self) -> &'static str {
        "board"
    }

    fn sent_pattern(&self, _: &[String]) -> Option<LaserPattern> {
        None
    }

    fn brightness(&self, surface: Surface) -> u32 {
        match surface {
            Surface::Normal => 40,
            Surface::Shiny => 120,
            Surface::Dark => 200,
        }
    }

    fn brightest(&self) -> u32 {
        200
    }

    fn working_distance(&self) -> WorkingDistance {
        WorkingDistance {
            range: 300.0..=500.0,
            precise_to: 400.0,
        }
    }

    fn full_field(&self) -> Option<&'static dyn FullField> {
        None
    }
}

/// Nothing is connected, so that no test can reach a real scanner.
pub struct NoScanners;

pub fn not_connected() -> ConnectError {
    ConnectError::NotConnected("scanner".into())
}

impl Scanners for NoScanners {
    fn default_model(&self) -> Model {
        &OtherScanner
    }

    fn recorded_model(&self, id: Option<&str>) -> Option<Model> {
        recorded_model(id)
    }

    fn connected_model(&self) -> Result<Model, ConnectError> {
        Err(not_connected())
    }

    fn connect_to(&self, _: Model) -> Result<Box<dyn Scanner>, ConnectError> {
        Err(not_connected())
    }

    fn video_formats(&self, _: VideoCamera) -> Result<Vec<VideoFormat>, VideoError> {
        Err(VideoError::NotFound)
    }

    fn start_video(&self, _: VideoCamera, _: &VideoFormat) -> Result<Box<dyn Video>, VideoError> {
        Err(VideoError::NotFound)
    }
}
