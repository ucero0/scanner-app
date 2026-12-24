//! Calibration files in a folder, such as a copy that Revo Scan made.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use calibration::Rectifier;
use device_api::{CalibrationFiles, CalibrationPart, Model};
use scanning::load_rectifier;

pub fn read(folder: &Path, model: Model, parts: &[CalibrationPart]) -> Result<CalibrationFiles> {
    model.collect_files(parts, |name| read_file(&folder.join(name)))
}

pub fn read_rectifier(folder: &Path, model: Model) -> Result<Rectifier> {
    let files = read(folder, model, &[CalibrationPart::Stereo])?;
    Ok(load_rectifier(model, &files)?)
}

pub fn write(folder: &Path, files: &CalibrationFiles) -> Result<()> {
    for (name, data) in files.iter() {
        let path = folder.join(name);
        fs::write(&path, data).with_context(|| format!("could not write {}", path.display()))?;
    }
    Ok(())
}

pub fn read_file(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).with_context(|| format!("could not read {}", path.display()))
}
