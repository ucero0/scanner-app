//! Command-line tools for testing the scanner.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use calibration::StereoCalibration;
use clap::{Parser, Subcommand};
use device::{ConnectError, ReadableFile, Scanner, find_scanners};
use tracing_subscriber::EnvFilter;

mod video;

use video::CameraArgs;

#[derive(Parser)]
#[command(name = "scanner", about = "Tools for the MetroY Ultra", version)]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List connected scanners, without sending them any command
    Info,
    /// Read the calibration from the scanner (changes nothing on it)
    Calibration {
        /// Folder with a copy to compare against, such as Revo Scan's
        #[arg(long, value_name = "FOLDER")]
        compare: Option<PathBuf>,
        /// Folder to save the files in. They are private: keep them out of Git
        #[arg(long, value_name = "FOLDER")]
        save: Option<PathBuf>,
    },
    /// List the video formats of both cameras, without starting video
    Formats,
    /// Save stereo image pairs as PNG files
    Grab {
        /// Folder for the images. Keep them out of Git
        folder: PathBuf,
        /// Number of pairs to save
        #[arg(long, default_value_t = 4)]
        count: u32,
        /// Save only every n-th frame
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..))]
        every: u32,
        #[command(flatten)]
        camera: CameraArgs,
    },
    /// Measure how fast stereo frames arrive and whether any are lost
    Speed {
        #[arg(long, default_value_t = 10)]
        seconds: u64,
        #[command(flatten)]
        camera: CameraArgs,
    },
    /// Record raw frames with the settings and calibration
    Record {
        /// Folder for the recording [default: a new one in recordings]
        #[arg(long)]
        folder: Option<PathBuf>,
        #[arg(long, default_value_t = 10)]
        seconds: u64,
        #[command(flatten)]
        camera: CameraArgs,
    },
    /// Play a recording and check it, without a scanner
    Replay {
        folder: PathBuf,
        /// Keep the original timing instead of going as fast as possible
        #[arg(long)]
        real_time: bool,
    },
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();
    match Args::parse().command {
        Command::Info => info(),
        Command::Formats => video::formats(),
        Command::Grab {
            folder,
            count,
            every,
            camera,
        } => video::grab(&folder, count, every, &camera),
        Command::Speed { seconds, camera } => video::speed(seconds, &camera),
        Command::Record {
            folder,
            seconds,
            camera,
        } => video::record(folder, seconds, &camera),
        Command::Replay { folder, real_time } => video::replay(&folder, real_time),
        Command::Calibration { compare, save } => {
            read_calibration(compare.as_deref(), save.as_deref())
        }
    }
}

fn info() -> Result<()> {
    let scanners = find_scanners()?;
    if scanners.is_empty() {
        bail!(ConnectError::NotConnected);
    }
    for scanner in scanners {
        println!("MetroY Ultra, serial {}", scanner.serial);
    }
    Ok(())
}

fn read_calibration(compare: Option<&Path>, save: Option<&Path>) -> Result<()> {
    let scanner = Scanner::connect()?;

    let stereo = scanner.read_file(ReadableFile::StereoCalibration)?;
    let text = std::str::from_utf8(&stereo).context("the calibration is not text")?;
    let c = StereoCalibration::from_yaml(text)?;
    c.check_serial(scanner.serial())?;
    println!(
        "Calibration is valid for this scanner: {}x{}, baseline {:.3} mm, made {}",
        c.width,
        c.height,
        c.baseline(),
        c.calibrated_at
    );

    let laser = scanner.read_file(ReadableFile::LaserCalibration)?;
    let files = [
        (ReadableFile::StereoCalibration, stereo),
        (ReadableFile::LaserCalibration, laser),
    ];
    for (file, data) in &files {
        println!("Read {} ({} bytes)", file.file_name(), data.len());
    }
    if let Some(folder) = save {
        save_files(folder, &files)?;
    }
    if let Some(folder) = compare {
        compare_files(folder, &files)?;
    }
    Ok(())
}

fn save_files(folder: &Path, files: &[(ReadableFile, Vec<u8>)]) -> Result<()> {
    fs::create_dir_all(folder)?;
    for (file, data) in files {
        let path = folder.join(file.file_name());
        fs::write(&path, data).with_context(|| format!("could not write {}", path.display()))?;
    }
    println!("Saved to {}", folder.display());
    Ok(())
}

fn compare_files(folder: &Path, files: &[(ReadableFile, Vec<u8>)]) -> Result<()> {
    let mut all_same = true;
    for (file, data) in files {
        let path = folder.join(file.file_name());
        let copy = fs::read(&path).with_context(|| format!("could not read {}", path.display()))?;
        let same = copy == *data;
        all_same &= same;
        let verdict = if same {
            "identical to"
        } else {
            "DIFFERENT from"
        };
        println!("{} is {verdict} the copy on disk", file.file_name());
    }
    if !all_same {
        bail!("the scanner and the copy on disk do not match");
    }
    Ok(())
}
