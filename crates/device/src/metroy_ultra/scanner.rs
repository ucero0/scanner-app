//! The open command channel.

use std::time::Duration;

use device_api::{
    CalibrationFiles, CalibrationPart, CommandError, ConnectError, DepthSize, FoundScanner,
    FullFieldBrightness, LaserSetup, Model, ReadError, Scanner, ScannerLight, Temperatures,
};

use super::files::ReadableFile;
use super::light::Light;
use super::reader::{read_file, read_temperatures};
use super::{MetroYUltra, REVOPOINT_PROGRAMS};
use crate::programs::running_program;
use crate::usb::HidLink;

const READ_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) struct Connection {
    link: HidLink,
    serial: String,
}

impl Connection {
    pub fn open(found: &FoundScanner) -> Result<Self, ConnectError> {
        let running = running_program(REVOPOINT_PROGRAMS)
            .map_err(|e| ConnectError::ProcessCheck(e.to_string()))?;
        if let Some(program) = running {
            return Err(ConnectError::InUse(program));
        }
        Ok(Self {
            link: HidLink::open(found)?,
            serial: found.serial.clone(),
        })
    }
}

impl Scanner for Connection {
    fn model(&self) -> Model {
        &MetroYUltra
    }

    fn serial(&self) -> &str {
        &self.serial
    }

    fn read_calibration(&self, parts: &[CalibrationPart]) -> Result<CalibrationFiles, ReadError> {
        let files = parts.iter().flat_map(|&part| ReadableFile::of_part(part));
        let read = |&file: &ReadableFile| {
            Ok((file.file_name(), read_file(&self.link, file, READ_TIMEOUT)?))
        };
        files.map(read).collect()
    }

    fn temperatures(&self) -> Result<Temperatures, ReadError> {
        read_temperatures(&self.link, READ_TIMEOUT)
    }

    fn start_laser(
        self: Box<Self>,
        setup: LaserSetup,
    ) -> Result<Box<dyn ScannerLight>, CommandError> {
        Ok(Box::new(Light::start_laser(self.link, setup)?))
    }

    fn start_full_field(
        self: Box<Self>,
        size: DepthSize,
        brightness: FullFieldBrightness,
    ) -> Result<Box<dyn ScannerLight>, CommandError> {
        Ok(Box::new(Light::start_full_field(
            self.link, size, brightness,
        )?))
    }

    fn light_without_setup(self: Box<Self>) -> Box<dyn ScannerLight> {
        Box::new(Light::without_setup(self.link))
    }
}
