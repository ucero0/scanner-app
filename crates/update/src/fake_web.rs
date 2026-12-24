//! A made-up release, served without a network.

use std::collections::BTreeMap;
use std::io::{Cursor, Write};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::release::{LATEST, SUMS, package_name};
use crate::verify::Hashing;
use crate::{Version, Web, WebError};

/// What the new program contains.
pub const NEW_PROGRAM: &[u8] = b"the new program";
const PIECE: usize = 16;

pub struct FakeWeb {
    answers: BTreeMap<String, Vec<u8>>,
    package: String,
    /// While this is set, a download goes on without an end.
    pub hangs: AtomicBool,
    asked: Mutex<Vec<String>>,
}

impl FakeWeb {
    /// A release with everything that belongs to it, and with files that must
    /// never be unpacked.
    pub fn new(version: &str) -> Self {
        let folder = "scanner-app-portable";
        Self::with_files(
            version,
            &[
                (&format!("{folder}/scanner-app.exe"), NEW_PROGRAM),
                (&format!("{folder}/README.txt"), b"new text"),
                (
                    &format!("{folder}/licences/egui/LICENSE-MIT"),
                    b"new licence",
                ),
                (&format!("{folder}/scans/mine.ply"), b"not mine"),
                (&format!("{folder}/logs/window.toml"), b"not mine"),
                (&format!("{folder}/other.dll"), b"unknown"),
                (&format!("{folder}/../../outside.txt"), b"outside"),
                (&format!("{folder}/licences/../scans/mine.ply"), b"not mine"),
            ],
        )
    }

    /// # Panics
    /// If the version or a name is not possible.
    #[allow(clippy::unwrap_used)]
    pub fn with_files(version: &str, files: &[(&str, &[u8])]) -> Self {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, content) in files {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(content).unwrap();
        }
        let package = zip.finish().unwrap().into_inner();
        let mut hashing = Hashing::new(std::io::sink());
        hashing.write_all(&package).unwrap();
        let hash = hashing.finish().1;

        let name = package_name(&Version::parse(version).unwrap());
        let pages = "https://github.com/ucero0/scanner-app/releases";
        let address = |file: &str| format!("{pages}/download/v{version}/{file}");
        let sums = format!("{}  other.zip\n{hash}  {name}\n", "0".repeat(64));
        let asset = |name: &str, size: usize| {
            let address = address(name);
            format!(r#"{{"name":"{name}","size":{size},"browser_download_url":"{address}"}}"#)
        };
        let answer = format!(
            r###"{{"tag_name":"v{version}","html_url":"{pages}/tag/v{version}",
            "body":"## Better","assets":[{},{}]}}"###,
            asset(&name, package.len()),
            asset(SUMS, sums.len()),
        );
        let answers = [
            (LATEST.to_owned(), answer.into_bytes()),
            (address(SUMS), sums.into_bytes()),
            (address(&name), package),
        ];
        Self {
            answers: answers.into(),
            package: address(&name),
            hangs: AtomicBool::new(false),
            asked: Mutex::default(),
        }
    }

    /// Changes what GitHub says about the release.
    pub fn change_answer(&mut self, from: &str, to: &str) {
        if let Some(answer) = self.answers.get_mut(LATEST) {
            *answer = String::from_utf8_lossy(answer).replace(from, to).into();
        }
    }

    /// The download has the right length, but one byte is wrong.
    pub fn damage_package(&mut self) {
        let package = self.answers.get_mut(&self.package);
        if let Some(byte) = package.and_then(|p| p.last_mut()) {
            *byte ^= 1;
        }
    }

    /// How many requests there were.
    pub fn requests(&self) -> usize {
        self.asked.lock().map_or(0, |asked| asked.len())
    }

    fn answer(&self, url: &str) -> Result<&[u8], WebError> {
        if let Ok(mut asked) = self.asked.lock() {
            asked.push(url.to_owned());
        }
        let answer = self.answers.get(url).ok_or(WebError::Refused(404))?;
        Ok(answer)
    }
}

impl Web for FakeWeb {
    fn get(&self, url: &str, limit: u64) -> Result<Vec<u8>, WebError> {
        let answer = self.answer(url)?;
        if answer.len() as u64 > limit {
            return Err(WebError::TooLong);
        }
        Ok(answer.to_vec())
    }

    fn download(&self, url: &str, limit: u64, to: &mut dyn Write) -> Result<(), WebError> {
        if self.answer(url)?.len() as u64 > limit {
            return Err(WebError::TooLong);
        }
        for piece in self.answer(url)?.chunks(PIECE) {
            while self.hangs.load(Ordering::Relaxed) {
                // Asks whether the download is still wanted.
                _ = to.write(&[]).map_err(WebError::Write)?;
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            to.write_all(piece).map_err(WebError::Write)?;
        }
        Ok(())
    }
}
