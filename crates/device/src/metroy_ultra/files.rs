use device_api::CalibrationPart;

/// The only files on the scanner that this app may read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReadableFile {
    /// Stereo calibration, as OpenCV YAML.
    StereoCalibration,
    /// Where each laser line of the cross and parallel patterns shines.
    LaserCalibration,
    /// Temperature during calibration, as JSON.
    CalibrationTemperature,
    /// Focal length and centre of the colour camera. The user approved this
    /// file and the next two on 2026-12-23.
    ColorCamera,
    /// Lens distortion of the colour camera.
    ColorDistortion,
    /// Position of the colour camera, seen from the left infrared camera.
    ColorPosition,
}

impl ReadableFile {
    pub fn of_part(part: CalibrationPart) -> &'static [Self] {
        match part {
            CalibrationPart::Stereo => &[Self::StereoCalibration],
            CalibrationPart::LaserLines => &[Self::LaserCalibration],
            CalibrationPart::Color => &[
                Self::ColorCamera,
                Self::ColorDistortion,
                Self::ColorPosition,
            ],
            CalibrationPart::Temperature => &[Self::CalibrationTemperature],
        }
    }

    pub fn file_name(self) -> &'static str {
        match self {
            Self::StereoCalibration => "camparam.yaml",
            Self::LaserCalibration => "metroExtra.bin",
            Self::CalibrationTemperature => "calibTemperature.json",
            Self::ColorCamera => "Prgb.bin",
            Self::ColorDistortion => "Distort.bin",
            Self::ColorPosition => "LC_RT.bin",
        }
    }

    pub fn device_path(self) -> &'static str {
        match self {
            Self::StereoCalibration => "/data/camparam/camparam.yaml",
            Self::LaserCalibration => "/data/camparam/metroExtra.bin",
            Self::CalibrationTemperature => "/data/camparam/calibTemperature.json",
            Self::ColorCamera => "/data/camparam/Prgb.bin",
            Self::ColorDistortion => "/data/camparam/Distort.bin",
            Self::ColorPosition => "/data/camparam/LC_RT.bin",
        }
    }
}
