//! A stand-in for a connected scanner that notes every step, for tests of the
//! order in which laser and camera are used (story S-05).

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use device_api::other_scanner::{OtherScanner, SIZE, join, recorded_model};
use device_api::{
    CalibrationFiles, CalibrationPart, CommandError, ConnectError, DepthSize, FullFieldBrightness,
    LaserSetup, Model, RawFrame, ReadError, Scanner, ScannerLight, Scanners, Temperatures, Video,
    VideoCamera, VideoError, VideoFormat,
};

#[derive(Default)]
struct Desk {
    steps: Vec<&'static str>,
    is_lit: bool,
    ignores_laser_off: bool,
    refuses_start: bool,
    first_frame_after: Duration,
}

/// Clones share the same scanner.
#[derive(Clone, Default)]
pub struct FakeScanners(Arc<Mutex<Desk>>);

impl FakeScanners {
    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.0.lock().unwrap()
    }

    /// Everything that happened since the last call.
    pub fn take_steps(&self) -> Vec<&'static str> {
        std::mem::take(&mut self.desk().steps)
    }

    pub fn is_lit(&self) -> bool {
        self.desk().is_lit
    }

    /// The laser then only goes off with the camera.
    pub fn ignore_laser_off(&self) {
        self.desk().ignores_laser_off = true;
    }

    pub fn refuse_start(&self) {
        self.desk().refuses_start = true;
    }

    /// Nobody really waits: a shorter patience just gets no frame.
    pub fn delay_first_frame(&self, delay: Duration) {
        self.desk().first_frame_after = delay;
    }

    fn note(&self, step: &'static str) {
        self.desk().steps.push(step);
    }
}

impl Scanners for FakeScanners {
    fn default_model(&self) -> Model {
        &OtherScanner
    }

    fn recorded_model(&self, id: Option<&str>) -> Option<Model> {
        recorded_model(id)
    }

    fn connected_model(&self) -> Result<Model, ConnectError> {
        Ok(&OtherScanner)
    }

    fn connect_to(&self, _: Model) -> Result<Box<dyn Scanner>, ConnectError> {
        self.note("connect");
        Ok(Box::new(Connection(self.clone())))
    }

    fn video_formats(&self, _: VideoCamera) -> Result<Vec<VideoFormat>, VideoError> {
        let format = |[width, height]: [usize; 2]| VideoFormat {
            encoding: "GREY".to_owned(),
            width: width as u32,
            height: height as u32,
            frame_rate: 88.0,
        };
        Ok(vec![format([1, 1]), format(SIZE)])
    }

    /// Lights the laser, as the real one does.
    fn start_video(
        &self,
        _: VideoCamera,
        format: &VideoFormat,
    ) -> Result<Box<dyn Video>, VideoError> {
        assert_eq!([format.width as usize, format.height as usize], SIZE);
        self.note("camera on");
        self.desk().is_lit = true;
        Ok(Box::new(Camera(self.clone())))
    }
}

struct Camera(FakeScanners);

impl Video for Camera {
    fn next_frame(&self, timeout: Duration) -> Result<RawFrame, VideoError> {
        if timeout.is_zero() || timeout < self.0.desk().first_frame_after {
            return Err(VideoError::Stalled(timeout));
        }
        self.0.desk().first_frame_after = Duration::ZERO;
        let line = if self.0.is_lit() { 200 } else { 10 };
        let mut image = vec![10; SIZE[0] * SIZE[1]];
        for row in 100..300 {
            let start = row * SIZE[0] + 300;
            image[start..start + 5].fill(line);
        }
        Ok(RawFrame {
            number: 0,
            time: Duration::ZERO,
            data: join(image.clone(), image),
        })
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        self.0.note("camera off");
        self.0.desk().is_lit = false;
    }
}

struct Connection(FakeScanners);

impl Drop for Connection {
    fn drop(&mut self) {
        self.0.note("disconnect");
    }
}

impl Scanner for Connection {
    fn model(&self) -> Model {
        &OtherScanner
    }

    fn serial(&self) -> &str {
        "TEST"
    }

    fn read_calibration(&self, _: &[CalibrationPart]) -> Result<CalibrationFiles, ReadError> {
        Ok(CalibrationFiles::from_iter([]))
    }

    fn temperatures(&self) -> Result<Temperatures, ReadError> {
        unimplemented!("a scan does not ask for it")
    }

    fn start_laser(self: Box<Self>, _: LaserSetup) -> Result<Box<dyn ScannerLight>, CommandError> {
        if self.0.desk().refuses_start {
            return Err(CommandError::Link(ReadError::NoAnswer));
        }
        self.0.note("set up laser");
        self.0.desk().is_lit = true;
        Ok(Box::new(Light(*self)))
    }

    fn start_full_field(
        self: Box<Self>,
        _: DepthSize,
        _: FullFieldBrightness,
    ) -> Result<Box<dyn ScannerLight>, CommandError> {
        unimplemented!("this scanner has no Full-field HD")
    }

    fn light_without_setup(self: Box<Self>) -> Box<dyn ScannerLight> {
        Box::new(Light(*self))
    }
}

struct Light(Connection);

impl Light {
    fn scanners(&self) -> &FakeScanners {
        &self.0.0
    }

    fn switch(&self, is_on: bool) {
        let mut desk = self.scanners().desk();
        desk.is_lit = is_on || (desk.is_lit && desk.ignores_laser_off);
    }
}

impl ScannerLight for Light {
    fn set_power(&mut self, is_on: bool) -> Result<(), CommandError> {
        let step = if is_on { "laser on" } else { "laser off" };
        self.scanners().note(step);
        self.switch(is_on);
        Ok(())
    }

    fn set_lamp(&mut self, is_on: bool) -> Result<(), CommandError> {
        let step = if is_on { "lamp on" } else { "lamp off" };
        self.scanners().note(step);
        Ok(())
    }

    fn set_brightness(&mut self, _: u32) -> Result<(), CommandError> {
        self.scanners().note("brightness");
        Ok(())
    }

    fn take_shot(&mut self) -> Result<(), CommandError> {
        unimplemented!("this scanner has no Full-field HD")
    }

    fn sent(&self) -> Vec<String> {
        Vec::new()
    }
}

impl Drop for Light {
    fn drop(&mut self) {
        self.scanners().note("end light");
        self.switch(false);
    }
}
