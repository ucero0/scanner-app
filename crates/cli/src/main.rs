//! Command-line tools for testing the scanner.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use calibration::StereoCalibration;
use clap::{Parser, Subcommand};
use device::{ConnectError, DepthSize, FullFieldBrightness, ReadableFile, Scanner, find_scanners};
use recon::ProfileSettings;
use scanning::{Lines, ScanSettings};
use tracing_subscriber::EnvFilter;
use tracking::MarkerSettings;

mod align;
mod dots;
mod frames;
mod full_field;
mod part;
mod points;
mod scan;
mod shots;
mod temperature;
mod track;
mod turn_scan;
mod turntable_control;
mod video;

use crate::part::PartAction;
use turn_scan::TurnScanArgs;
use turntable_control::TurntableAction;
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
    /// Show the scanner's temperature now and at calibration (laser stays off)
    Temperature,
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
    /// Save Full-field HD frames, where the scanner calculates the depth.
    /// This turns the light on and changes scanner settings
    DepthFrame {
        /// New folder for the frames. Keep it out of Git
        folder: PathBuf,
        /// Number of frames to save
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..=20))]
        count: u32,
        /// Use continuous 800x600 video instead of single 1600x1200 shots
        #[arg(long)]
        small: bool,
        /// Low for light objects, high for dark ones: 1 to 10, the same as
        /// "Exposure" in Revo Scan
        #[arg(long, default_value = "1", value_parser = parse_brightness)]
        brightness: FullFieldBrightness,
        /// Also take a photo and save the last frame as coloured points
        #[arg(long, conflicts_with = "small")]
        color: bool,
        /// Confirm that the laser may light up. Point it away from eyes first
        #[arg(long)]
        allow_laser: bool,
    },
    /// Scan an object on the turntable in Full-field HD with colour. The plate
    /// needs markers. This turns the light on and moves the table
    TurnScan {
        /// New folder for the shots and the result, scan.ply. Keep it out of Git
        folder: PathBuf,
        #[command(flatten)]
        args: TurnScanArgs,
        /// Low for light objects, high for dark ones: 1 to 10
        #[arg(long, default_value = "1", value_parser = parse_brightness)]
        brightness: FullFieldBrightness,
        /// Leave out points lower than this over the plate, in millimetres
        #[arg(long, default_value_t = 1.0)]
        above: f64,
        /// Confirm that the laser may light up. Point it away from eyes first
        #[arg(long)]
        allow_laser: bool,
    },
    /// Join the shots of an earlier turn-scan again. Needs no scanner
    TurnJoin {
        folder: PathBuf,
        /// Leave out points lower than this over the plate, in millimetres
        #[arg(long, default_value_t = 1.0, allow_negative_numbers = true)]
        above: f64,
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
    /// Make 3D points from one frame of a recording, without a scanner
    Points {
        folder: PathBuf,
        /// Which frame to use, counted from 0
        #[arg(long, default_value_t = 0)]
        frame: usize,
        /// Nearest accepted distance in millimetres
        #[arg(long, default_value_t = ProfileSettings::default().near)]
        near: f64,
        /// Farthest accepted distance in millimetres
        #[arg(long, default_value_t = ProfileSettings::default().far)]
        far: f64,
        /// Folder with flat board images of the same single line. They show
        /// where the laser shines, so reflections can be removed
        #[arg(long, value_name = "FOLDER")]
        board: Option<PathBuf>,
        /// Save the points as a PLY file
        #[arg(long, value_name = "FILE")]
        save: Option<PathBuf>,
    },
    /// Measure the dot spacing of a calibration board, without a scanner
    Dots {
        /// A recording, or a folder with IRDataL0.bin, IRDataR0.bin and so on
        folder: PathBuf,
        /// Folder with the scanner's camparam.yaml. Recordings have their own
        #[arg(long, default_value = "calibration-data")]
        calibration: PathBuf,
    },
    /// Measure the reflective markers in a recording, without a scanner
    Markers {
        folder: PathBuf,
        /// Diameter of the bright part of a marker in millimetres. It is used
        /// to reject wrong matches
        #[arg(long, default_value_t = MarkerSettings::default().diameter)]
        diameter: f64,
        /// Nearest accepted distance in millimetres
        #[arg(long, default_value_t = MarkerSettings::default().near)]
        near: f64,
        /// Farthest accepted distance in millimetres
        #[arg(long, default_value_t = MarkerSettings::default().far)]
        far: f64,
    },
    /// Join the laser lines of a whole recording into one cloud of 3D points
    Scan {
        folder: PathBuf,
        /// Where to save the points, as a PLY file
        #[arg(long, value_name = "FILE")]
        save: PathBuf,
        /// Folder with flat board images of the same single line. They show
        /// where the laser shines, so reflections can be removed
        #[arg(long, value_name = "FOLDER")]
        board: Option<PathBuf>,
        /// Folder of a turn-scan that gives the points their colours. The object
        /// must not have moved on the plate between the two
        #[arg(long, value_name = "FOLDER")]
        photos: Option<PathBuf>,
        /// Lowest height over the plate to keep, in millimetres
        #[arg(long, default_value_t = ScanSettings::default().above)]
        above: f64,
        /// Keep the plate and the background too
        #[arg(long)]
        keep_all: bool,
        /// Diameter of the bright part of a marker in millimetres
        #[arg(long, default_value_t = MarkerSettings::default().diameter)]
        diameter: f64,
        #[arg(long, default_value_t = MarkerSettings::default().near)]
        near: f64,
        #[arg(long, default_value_t = MarkerSettings::default().far)]
        far: f64,
    },
    /// Fit a scan of a moved object to another scan by its shape. Needs no
    /// scanner. The scans must be PLY files without the plate
    Align {
        /// This scan stays where it is
        fixed: PathBuf,
        /// This scan is moved
        moved: PathBuf,
        /// Save both scans together, each in its own colour, as a PLY file.
        /// Also when the result is not certain
        #[arg(long, value_name = "FILE")]
        save: Option<PathBuf>,
    },
    /// Keep the scans of one part together, each in its place. Needs no scanner
    #[command(alias = "project")]
    Part {
        #[command(subcommand)]
        action: PartAction,
    },
    /// Follow the movement of a turntable or the scanner in a recording
    Track {
        folder: PathBuf,
        /// Diameter of the bright part of a marker in millimetres
        #[arg(long, default_value_t = MarkerSettings::default().diameter)]
        diameter: f64,
        #[arg(long, default_value_t = MarkerSettings::default().near)]
        near: f64,
        #[arg(long, default_value_t = MarkerSettings::default().far)]
        far: f64,
        /// Save every marker position as a CSV table
        #[arg(long, value_name = "FILE")]
        save: Option<PathBuf>,
    },
    /// Control Revopoint's dual-axis turntable over Bluetooth
    Turntable {
        #[command(subcommand)]
        action: TurntableAction,
    },
    /// Make 3D points from Revo Scan's flat board images and measure flatness
    Board {
        /// Folder with LaserDataL0.bin, LaserDataR0.bin and so on
        folder: PathBuf,
        /// Folder with the scanner's camparam.yaml
        #[arg(long, default_value = "calibration-data")]
        calibration: PathBuf,
        /// Save the points as a PLY file
        #[arg(long, value_name = "FILE")]
        save: Option<PathBuf>,
    },
}

fn parse_brightness(text: &str) -> Result<FullFieldBrightness, String> {
    let step = text.parse().ok().and_then(FullFieldBrightness::new);
    step.ok_or_else(|| "use a whole number from 1 to 10".into())
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();
    match Args::parse().command {
        Command::Info => info(),
        Command::Temperature => temperature::show(),
        Command::Formats => video::formats(),
        Command::Grab {
            folder,
            count,
            every,
            camera,
        } => video::grab(&folder, count, every, &camera),
        Command::DepthFrame {
            folder,
            count,
            small,
            brightness,
            color,
            allow_laser,
        } => {
            let size = if small {
                DepthSize::Small
            } else {
                DepthSize::Full
            };
            full_field::save_frames(&folder, count, size, brightness, color, allow_laser)
        }
        Command::TurnScan {
            folder,
            args,
            brightness,
            above,
            allow_laser,
        } => turn_scan::scan(&folder, &args, brightness, above, allow_laser),
        Command::TurnJoin { folder, above } => turn_scan::join(&folder, above),
        Command::Speed { seconds, camera } => video::speed(seconds, &camera),
        Command::Record {
            folder,
            seconds,
            camera,
        } => video::record(folder, seconds, &camera),
        Command::Replay { folder, real_time } => video::replay(&folder, real_time),
        Command::Points {
            folder,
            frame,
            near,
            far,
            board,
            save,
        } => {
            let settings = ProfileSettings {
                near,
                far,
                sheet: None,
            };
            points::from_recording(&folder, frame, settings, board.as_deref(), save.as_deref())
        }
        Command::Dots {
            folder,
            calibration,
        } => dots::measure(&folder, &calibration),
        Command::Markers {
            folder,
            diameter,
            near,
            far,
        } => {
            let settings = MarkerSettings {
                diameter,
                near,
                far,
            };
            dots::measure_markers(&folder, &settings)
        }
        Command::Scan {
            folder,
            save,
            board,
            photos,
            above,
            keep_all,
            diameter,
            near,
            far,
        } => {
            let settings = ScanSettings {
                markers: MarkerSettings {
                    diameter,
                    near,
                    far,
                },
                laser: ProfileSettings {
                    near,
                    far,
                    sheet: None,
                },
                lines: Lines::Single,
                above,
                keep_all,
            };
            scan::build_cloud(
                &folder,
                settings,
                board.as_deref(),
                photos.as_deref(),
                &save,
            )
        }
        Command::Align { fixed, moved, save } => align::align(&fixed, &moved, save.as_deref()),
        Command::Part { action } => part::perform(action),
        Command::Track {
            folder,
            diameter,
            near,
            far,
            save,
        } => {
            let settings = MarkerSettings {
                diameter,
                near,
                far,
            };
            track::follow(&folder, &settings, save.as_deref())
        }
        Command::Turntable { action } => turntable_control::perform(action),
        Command::Board {
            folder,
            calibration,
            save,
        } => points::from_board(&folder, &calibration, save.as_deref()),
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
    let mut files = vec![
        (ReadableFile::StereoCalibration, stereo),
        (ReadableFile::LaserCalibration, laser),
    ];
    for file in ReadableFile::COLOR_CALIBRATION {
        files.push((file, scanner.read_file(file)?));
    }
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
