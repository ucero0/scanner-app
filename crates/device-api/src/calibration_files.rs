use calibration::CalibrationError;

/// Calibration files with their names, from a scanner, a recording or a folder.
#[derive(Debug, Clone, Default)]
pub struct CalibrationFiles(Vec<(&'static str, Vec<u8>)>);

impl CalibrationFiles {
    pub fn get(&self, name: &'static str) -> Result<&[u8], CalibrationError> {
        let found = self.iter().find(|(n, _)| *n == name);
        found
            .map(|(_, data)| data)
            .ok_or(CalibrationError::Missing(name))
    }

    pub fn iter(&self) -> impl Iterator<Item = (&'static str, &[u8])> {
        self.0.iter().map(|(name, data)| (*name, &data[..]))
    }
}

impl FromIterator<(&'static str, Vec<u8>)> for CalibrationFiles {
    fn from_iter<T: IntoIterator<Item = (&'static str, Vec<u8>)>>(files: T) -> Self {
        Self(files.into_iter().collect())
    }
}

impl Extend<(&'static str, Vec<u8>)> for CalibrationFiles {
    fn extend<T: IntoIterator<Item = (&'static str, Vec<u8>)>>(&mut self, files: T) {
        self.0.extend(files);
    }
}

impl IntoIterator for CalibrationFiles {
    type Item = (&'static str, Vec<u8>);
    type IntoIter = std::vec::IntoIter<Self::Item>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}
