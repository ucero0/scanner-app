//! The Revopoint MetroY Ultra. Everything known about it is in
//! `docs/devices/METROY_ULTRA.md`.
//!
//! Its HID command channel has full rights on the scanner, so this module only
//! reads approved files (`files.rs`) and sends approved settings
//! (`settings.rs`). Nothing else can reach the channel from outside.

mod buttons;
mod color_frame;
mod depth_frame;
mod files;
mod light;
mod protocol;
mod reader;
mod scanner;
mod settings;
mod stereo_frame;

use calibration::{CalibrationError, ColorCalibration, LaserLines, StereoCalibration};
use device_api::{
    ButtonWatcher, CalibrationFiles, CalibrationPart, ConnectError, DepthFrame, DepthSize,
    FoundScanner, FrameSizeError, FullField, FullFieldBrightness, LaserPattern, Photo, RawFrame,
    Scanner, ScannerModel, StereoFrame, Surface, UsbId, VideoCamera, VideoFormat, WorkingDistance,
};

use files::ReadableFile;

const USB_ID: UsbId = UsbId {
    vendor: 0x2207,
    product: 0x110C,
};

/// Programs that can be using the scanner.
const REVOPOINT_PROGRAMS: &[&str] = &["revoscan", "revo scan", "revometro", "revo metro"];

pub(crate) struct MetroYUltra;

impl ScannerModel for MetroYUltra {
    fn id(&self) -> &'static str {
        "metroy-ultra"
    }

    fn name(&self) -> &'static str {
        "MetroY Ultra"
    }

    fn usb_id(&self) -> UsbId {
        USB_ID
    }

    fn open(&self, found: &FoundScanner) -> Result<Box<dyn Scanner>, ConnectError> {
        Ok(Box::new(scanner::Connection::open(found)?))
    }

    fn stereo_camera(&self) -> VideoCamera {
        camera("Stereo", 0)
    }

    fn is_stereo_format(&self, format: &VideoFormat) -> bool {
        stereo_frame::is_format(format)
    }

    fn stereo_frame<'a>(&self, raw: &'a RawFrame) -> Result<StereoFrame<'a>, FrameSizeError> {
        stereo_frame::decode(raw)
    }

    fn stereo_images<'a>(
        &self,
        left: &'a [u8],
        right: &'a [u8],
    ) -> Result<StereoFrame<'a>, FrameSizeError> {
        stereo_frame::from_images(left, right)
    }

    fn button_watcher(&self) -> Box<dyn ButtonWatcher> {
        Box::new(buttons::Watcher::default())
    }

    fn file_names(&self, part: CalibrationPart) -> Vec<&'static str> {
        let files = ReadableFile::of_part(part).iter();
        files.map(|file| file.file_name()).collect()
    }

    fn stereo_calibration(
        &self,
        files: &CalibrationFiles,
    ) -> Result<StereoCalibration, CalibrationError> {
        let file = files.get(ReadableFile::StereoCalibration.file_name())?;
        StereoCalibration::from_yaml(str::from_utf8(file).map_err(|_| CalibrationError::NotText)?)
    }

    fn laser_lines(&self, files: &CalibrationFiles) -> Result<LaserLines, CalibrationError> {
        LaserLines::from_bytes(files.get(ReadableFile::LaserCalibration.file_name())?)
    }

    fn calibration_temperature(&self, files: &CalibrationFiles) -> Result<f64, CalibrationError> {
        let name = ReadableFile::CalibrationTemperature.file_name();
        let json = serde_json::from_slice::<serde_json::Value>(files.get(name)?);
        let temperature = json.ok().and_then(|json| json["scanner"].as_f64());
        temperature.ok_or(CalibrationError::Invalid(name))
    }

    fn single_line_images(&self) -> &'static str {
        "laserPlane/imgD3"
    }

    fn sent_pattern(&self, sent: &[String]) -> Option<LaserPattern> {
        settings::sent_pattern(sent)
    }

    fn brightness(&self, surface: Surface) -> u32 {
        light::laser_brightness(surface)
    }

    fn brightest(&self) -> u32 {
        settings::BRIGHTEST
    }

    /// The range is Revopoint's. In our recordings, laser points scatter about
    /// 0.04 mm up to 300 mm, and almost twice as much at 340 mm.
    fn working_distance(&self) -> WorkingDistance {
        WorkingDistance {
            range: 200.0..=400.0,
            precise_to: 300.0,
        }
    }

    fn full_field(&self) -> Option<&'static dyn FullField> {
        Some(&Self)
    }
}

impl FullField for MetroYUltra {
    /// A white bust was full at the lowest steps and had holes at the highest, and
    /// a black profile worked at the highest (story H-01). Shiny is not tried yet.
    fn brightness(&self, surface: Surface) -> FullFieldBrightness {
        match surface {
            Surface::Normal | Surface::Shiny => FullFieldBrightness::DARKEST,
            Surface::Dark => FullFieldBrightness::BRIGHTEST,
        }
    }

    fn is_depth_format(&self, size: DepthSize, format: &VideoFormat) -> bool {
        depth_frame::is_format(size, format)
    }

    fn depth_frame<'a>(
        &self,
        size: DepthSize,
        raw: &'a RawFrame,
    ) -> Result<DepthFrame<'a>, FrameSizeError> {
        depth_frame::decode(size, raw)
    }

    fn color_camera(&self) -> VideoCamera {
        camera("Color", 2)
    }

    fn is_photo_format(&self, format: &VideoFormat) -> bool {
        color_frame::is_format(format)
    }

    fn photo(&self, raw: &RawFrame) -> Result<Photo, FrameSizeError> {
        color_frame::decode(raw)
    }

    fn color_calibration(
        &self,
        files: &CalibrationFiles,
    ) -> Result<ColorCalibration, CalibrationError> {
        let file = |file: ReadableFile| files.get(file.file_name());
        ColorCalibration::from_files(
            file(ReadableFile::ColorCamera)?,
            file(ReadableFile::ColorDistortion)?,
            file(ReadableFile::ColorPosition)?,
        )
    }
}

fn camera(name: &'static str, interface: u8) -> VideoCamera {
    VideoCamera {
        name,
        usb_id: USB_ID,
        interface,
        rivals: REVOPOINT_PROGRAMS,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_calibration_temperature() {
        let read = |file: &[u8]| {
            let files = CalibrationFiles::from_iter([("calibTemperature.json", file.to_vec())]);
            MetroYUltra.calibration_temperature(&files)
        };
        let file = br#"{"date":"2026-01-01 10:00:00","scanner":28.5,"scannerTempRecord":[28.4]}"#;
        assert_eq!(read(file), Ok(28.5));
        assert!(read(b"{}").is_err());
        assert!(read(b"\x01\x02").is_err());
    }

    #[test]
    fn a_calibration_that_is_not_text_is_refused() {
        let files = CalibrationFiles::from_iter([("camparam.yaml", vec![0xFF; 10])]);
        let result = MetroYUltra.stereo_calibration(&files);
        assert_eq!(result, Err(CalibrationError::NotText));
        let missing = MetroYUltra.laser_lines(&files);
        assert_eq!(missing, Err(CalibrationError::Missing("metroExtra.bin")));
    }
}
