//! A stand-in for the scanner that can be unplugged, for tests (story D-06).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use device::default_model;
use device_api::{
    CalibrationFiles, ConnectError, Model, RawFrame, Scanner, Scanners, Video, VideoCamera,
    VideoError, VideoFormat,
};
use recording::{FrameSource, RecordingError};
use scanning::{Light, LiveSource, Rectifier, ScanError, load_rectifier};

/// It sends frames like the default model.
const WIDTH: usize = 1600;
const HEIGHT: usize = 1200;
pub const FRAME_BYTES: usize = 2 * WIDTH * HEIGHT;

/// Two perfect cameras side by side. It fits the constants below.
const CALIBRATION: &[u8] = br#"%YAML:1.0
---
deviceID: "TEST0000000000L88"
lastTime: "20260101120000"
width: "1600"
height: "1200"
cameraMatrixL: !!opencv-matrix
   rows: 3
   cols: 3
   dt: d
   data: [ 1800., 0., 800., 0., 1800., 600., 0., 0., 1. ]
distCoeffL: !!opencv-matrix
   rows: 5
   cols: 1
   dt: d
   data: [ 0., 0., 0., 0., 0. ]
cameraMatrixR: !!opencv-matrix
   rows: 3
   cols: 3
   dt: d
   data: [ 1800., 0., 800., 0., 1800., 600., 0., 0., 1. ]
distCoeffR: !!opencv-matrix
   rows: 5
   cols: 1
   dt: d
   data: [ 0., 0., 0., 0., 0. ]
steroRotation: !!opencv-matrix
   rows: 3
   cols: 3
   dt: d
   data: [ 1., 0., 0., 0., 1., 0., 0., 0., 1. ]
steroTranslation: !!opencv-matrix
   rows: 3
   cols: 1
   dt: d
   data: [ -128., 0., 0. ]
pL: !!opencv-matrix
   rows: 3
   cols: 4
   dt: d
   data: [ 1800., 0., 800., 0., 0., 1800., 600., 0., 0., 0., 1., 0. ]
pR: !!opencv-matrix
   rows: 3
   cols: 4
   dt: d
   data: [ 1800., 0., 800., -230400., 0., 1800., 600., 0., 0., 0., 1., 0. ]
Q: !!opencv-matrix
   rows: 4
   cols: 4
   dt: d
   data: [ 1., 0., 0., -800., 0., 1., 0., -600., 0., 0., 0., 1800.,
       0., 0., 0.0078125, 0. ]
"#;
const FOCAL: f64 = 1800.0;
const BASELINE: f64 = 128.0;
const CENTER: [f64; 2] = [800.0, 600.0];

/// Markers on a plate that faces the scanner, in millimetres.
const MARKERS: [[f64; 2]; 8] = [
    [15.0, -70.0],
    [48.0, -84.0],
    [103.0, -62.0],
    [121.0, -18.0],
    [97.0, 41.0],
    [61.0, 77.0],
    [22.0, 58.0],
    [8.0, 3.0],
];
const MARKER_RADIUS: f64 = 3.0;
pub const PLATE_DISTANCE: f64 = 350.0;
/// The laser draws one upright line on an object above the plate.
const LINE_X: f64 = 64.0;
pub const LINE_LENGTH: f64 = 50.0;
const LINE_WIDTH: f64 = 0.9;
pub const OBJECT_HEIGHT: f64 = 20.0;

pub fn rectifier() -> Rectifier {
    let files = CalibrationFiles::from_iter([("camparam.yaml", CALIBRATION.to_vec())]);
    load_rectifier(default_model(), &files).unwrap()
}

/// Nothing is connected, so that no test can reach a real scanner.
pub struct NoScanners;

fn not_connected() -> ConnectError {
    ConnectError::NotConnected("scanner".into())
}

impl Scanners for NoScanners {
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

/// Shared between a test and its scanner.
#[derive(Default)]
pub struct Desk {
    pub is_unplugged: AtomicBool,
    /// Whether the scanner stands in another place.
    pub is_moved: AtomicBool,
    /// How often the laser was turned on after the start.
    pub restarts: AtomicUsize,
}

pub struct FakeScanner {
    desk: Arc<Desk>,
    number: u64,
    is_open: bool,
    /// Before and after the move.
    pictures: [Vec<u8>; 2],
}

impl FakeScanner {
    pub fn new(desk: Arc<Desk>) -> Self {
        Self {
            desk,
            number: 0,
            is_open: true,
            pictures: [[0.0, 0.0], [9.0, -6.0]].map(draw),
        }
    }

    fn check_cable(&self) -> Result<(), VideoError> {
        if self.desk.is_unplugged.load(Ordering::SeqCst) {
            Err(VideoError::Ended)
        } else {
            Ok(())
        }
    }
}

/// The left picture above the right one. `shift` moves everything in view.
fn draw(shift: [f64; 2]) -> Vec<u8> {
    let mut data = vec![20; FRAME_BYTES];
    let (left, right) = data.split_at_mut(WIDTH * HEIGHT);
    for (picture, camera_x) in [(left, 0.0), (right, BASELINE)] {
        // Lights every pixel within `reach` of a place that `is_bright` accepts.
        // It gets the distance from the middle, in millimetres.
        let mut light = |middle: [f64; 2],
                         reach: [f64; 2],
                         distance: f64,
                         is_bright: &dyn Fn(f64, f64) -> bool| {
            let scale = FOCAL / distance;
            let column = (middle[0] + shift[0] - camera_x) * scale + CENTER[0];
            let row = (middle[1] + shift[1]) * scale + CENTER[1];
            let around = |at: f64, reach: f64| {
                (at - reach * scale).floor() as usize..=(at + reach * scale).ceil() as usize
            };
            for y in around(row, reach[1]) {
                for x in around(column, reach[0]) {
                    if is_bright((x as f64 - column) / scale, (y as f64 - row) / scale) {
                        picture[y * WIDTH + x] = 200;
                    }
                }
            }
        };
        for marker in MARKERS {
            let is_marker = |x: f64, y: f64| x.hypot(y) <= MARKER_RADIUS;
            light(marker, [MARKER_RADIUS; 2], PLATE_DISTANCE, &is_marker);
        }
        let reach = [LINE_WIDTH / 2.0, LINE_LENGTH / 2.0];
        let is_line = |x: f64, y: f64| x.abs() <= reach[0] && y.abs() <= reach[1];
        light(
            [LINE_X, 0.0],
            reach,
            PLATE_DISTANCE - OBJECT_HEIGHT,
            &is_line,
        );
    }
    data
}

impl FrameSource for FakeScanner {
    fn next_frame(&mut self, _: Duration) -> Result<Option<RawFrame>, RecordingError> {
        assert!(self.is_open, "read after closing");
        thread::sleep(Duration::from_millis(11));
        self.check_cable()?;
        self.number += 1;
        let is_moved = self.desk.is_moved.load(Ordering::SeqCst);
        Ok(Some(RawFrame {
            number: self.number,
            time: Duration::ZERO,
            data: self.pictures[usize::from(is_moved)].clone(),
        }))
    }
}

impl LiveSource for FakeScanner {
    fn model(&self) -> Model {
        default_model()
    }

    fn pause(&mut self) -> Result<Light, ScanError> {
        Ok(Light::Off)
    }

    fn is_still_off(&mut self) -> Result<bool, ScanError> {
        if self.is_open {
            self.check_cable()?;
        }
        Ok(true)
    }

    fn resume(&mut self) -> Result<(), ScanError> {
        if self.check_cable().is_err() {
            return Err(not_connected().into());
        }
        self.is_open = true;
        self.desk.restarts.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn set_brightness(&mut self, _: u32) -> Result<(), ScanError> {
        Ok(())
    }

    fn close(&mut self) {
        self.is_open = false;
    }
}
