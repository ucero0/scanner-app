use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Result, bail};
use clap::{Args, ValueEnum};
use device::{UsbScanners, connect, connected_model, recorded_model, video_formats};
use device_api::{
    CalibrationPart, LaserPattern, LaserSetup, Model, RawFrame, StereoFrame, Surface,
};
use image::{ExtendedColorType, save_buffer};
use recording::{FrameSource, Pace, SessionReader, SessionWriter};
use scanning::LaserCamera;

use crate::temperature::Reading;

const FRAME_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Args)]
pub struct CameraArgs {
    /// Confirm that the laser may light up. Point it away from eyes first
    #[arg(long)]
    allow_laser: bool,
    /// Set up laser mode with this pattern. This changes scanner settings
    #[arg(long)]
    pattern: Option<Pattern>,
    /// What is being scanned. Dark and shiny use a brighter laser
    #[arg(long, requires = "pattern", default_value = "normal")]
    object: Object,
}

impl CameraArgs {
    fn check_laser_allowed(&self) -> Result<()> {
        check_laser_allowed(self.allow_laser)
    }
}

pub fn check_laser_allowed(is_allowed: bool) -> Result<()> {
    if !is_allowed {
        bail!(
            "opening the camera turns on the laser. Point the scanner away from \
             people, then add --allow-laser"
        );
    }
    Ok(())
}

/// Becomes true on Ctrl+C. Without this, Ctrl+C would end the program with the
/// laser still on.
pub fn watch_for_interrupt() -> Result<Arc<AtomicBool>> {
    let interrupted = Arc::new(AtomicBool::new(false));
    let flag = interrupted.clone();
    ctrlc::set_handler(move || flag.store(true, Ordering::Relaxed))?;
    Ok(interrupted)
}

#[derive(Clone, Copy, ValueEnum)]
enum Pattern {
    Cross,
    Single,
    Parallel,
}

#[derive(Clone, Copy, ValueEnum)]
enum Object {
    Normal,
    Dark,
    Shiny,
}

impl From<Object> for Surface {
    fn from(object: Object) -> Self {
        match object {
            Object::Normal => Self::Normal,
            Object::Dark => Self::Dark,
            Object::Shiny => Self::Shiny,
        }
    }
}

impl From<Pattern> for LaserPattern {
    fn from(pattern: Pattern) -> Self {
        match pattern {
            Pattern::Cross => Self::Cross,
            Pattern::Single => Self::Single,
            Pattern::Parallel => Self::Parallel,
        }
    }
}

/// The running camera. Dropping it turns the laser off.
struct Live {
    camera: LaserCamera,
    interrupted: Arc<AtomicBool>,
}

impl Live {
    fn start(args: &CameraArgs, model: Model) -> Result<Self> {
        args.check_laser_allowed()?;
        let interrupted = watch_for_interrupt()?;

        let setup = |pattern: Pattern| LaserSetup::new(model, pattern.into(), args.object.into());
        let camera = LaserCamera::start(Arc::new(UsbScanners), model, args.pattern.map(setup))?;
        Ok(Self {
            camera,
            interrupted,
        })
    }

    fn next(&self) -> Result<RawFrame> {
        if self.interrupted.load(Ordering::Relaxed) {
            bail!("stopped with Ctrl+C");
        }
        Ok(self.camera.next_frame(FRAME_TIMEOUT)?)
    }
}

/// Counts frames and lost frames, live or replayed.
#[derive(Default)]
struct Summary {
    frames: u64,
    bytes: u64,
    missing: u64,
    /// Frames the scanner took but never delivered.
    skipped: u64,
    last_counter: Option<u32>,
    first_time: Duration,
    last: Option<(u64, Duration)>,
    longest_gap: Duration,
    directions: BTreeMap<u8, u64>,
}

impl Summary {
    fn add(&mut self, raw: &RawFrame, frame: &StereoFrame) {
        if let Some((number, time)) = self.last {
            self.missing += raw.number.saturating_sub(number + 1);
            self.longest_gap = self.longest_gap.max(raw.time.saturating_sub(time));
        } else {
            self.first_time = raw.time;
        }
        self.last = Some((raw.number, raw.time));
        self.frames += 1;
        self.bytes += raw.data.len() as u64;
        *self.directions.entry(frame.direction).or_default() += 1;
        if let Some(last) = self.last_counter {
            let steps = u64::from(frame.counter.saturating_sub(last));
            self.skipped += steps.saturating_sub(1);
        }
        self.last_counter = Some(frame.counter);
    }

    fn print(&self) {
        let end = self.last.map_or(self.first_time, |(_, time)| time);
        let seconds = end.saturating_sub(self.first_time).as_secs_f64();
        if self.frames < 2 || seconds <= 0.0 {
            println!("{} frame(s)", self.frames);
            return;
        }
        let rate = (self.frames - 1) as f64 / seconds;
        println!(
            "{} frames over {seconds:.1} s: {rate:.1} per second, {:.0} MB/s",
            self.frames,
            rate * self.bytes as f64 / self.frames as f64 / 1e6
        );
        println!("Frames we lost: {}", self.missing);
        // The counter also has gaps where we lost frames ourselves.
        println!(
            "Frames the scanner skipped: {}",
            self.skipped.saturating_sub(self.missing)
        );
        println!(
            "Longest gap between frames: {:.1} ms",
            self.longest_gap.as_secs_f64() * 1e3
        );
        println!("Frames per direction value: {:?}", self.directions);
    }
}

pub fn formats() -> Result<()> {
    let model = connected_model()?;
    let color = model.full_field().map(|f| f.color_camera());
    for camera in [model.stereo_camera()].into_iter().chain(color) {
        println!("{} camera:", camera.name);
        for f in video_formats(camera)? {
            println!(
                "  {} {}x{} at {:.2} fps",
                f.encoding, f.width, f.height, f.frame_rate
            );
        }
    }
    Ok(())
}

pub fn grab(folder: &Path, count: u32, every: u32, camera: &CameraArgs) -> Result<()> {
    camera.check_laser_allowed()?;
    let model = connected_model()?;
    let live = Live::start(camera, model)?;
    fs::create_dir_all(folder)?;
    let mut saved = 0;
    while saved < count {
        let raw = live.next()?;
        if !raw.number.is_multiple_of(every.into()) {
            continue;
        }
        save_pair(folder, &raw, &model.stereo_frame(&raw)?)?;
        saved += 1;
    }
    println!("Saved {saved} pairs to {}", folder.display());
    Ok(())
}

fn save_pair(folder: &Path, raw: &RawFrame, frame: &StereoFrame) -> Result<()> {
    let name = format!("{:06}", raw.number);
    for (side, pixels) in [("left", frame.left), ("right", frame.right)] {
        save_buffer(
            folder.join(format!("{name}-{side}.png")),
            pixels,
            frame.width as u32,
            frame.height() as u32,
            ExtendedColorType::L8,
        )?;
    }
    let header: String = frame.header.iter().map(|b| format!("{b:02x}")).collect();
    let text = format!(
        "time {:.4} s\ndirection {}\nclock {} ms\ncounter {}\nheader {header}\n",
        raw.time.as_secs_f64(),
        frame.direction,
        frame.timestamp_ms,
        frame.counter
    );
    fs::write(folder.join(format!("{name}.txt")), text)?;
    Ok(())
}

pub fn speed(seconds: u64, camera: &CameraArgs) -> Result<()> {
    camera.check_laser_allowed()?;
    let model = connected_model()?;
    let live = Live::start(camera, model)?;
    let start = Instant::now();
    let mut summary = Summary::default();
    while start.elapsed() < Duration::from_secs(seconds) {
        let raw = live.next()?;
        summary.add(&raw, &model.stereo_frame(&raw)?);
    }
    summary.print();
    Ok(())
}

pub fn record(folder: Option<PathBuf>, seconds: u64, camera: &CameraArgs) -> Result<()> {
    camera.check_laser_allowed()?;
    let folder = match folder {
        Some(folder) => folder,
        None => {
            let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
            PathBuf::from("recordings").join(format!("session-{now}"))
        }
    };
    if std::path::absolute(&folder)?
        .to_string_lossy()
        .to_lowercase()
        .contains("onedrive")
    {
        bail!("recordings are too large for OneDrive; choose another folder");
    }

    // This connection closes before the camera opens, which needs its own.
    let (model, mut calibration, temperature) = {
        let scanner = connect()?;
        let parts = [CalibrationPart::Stereo, CalibrationPart::LaserLines];
        let calibration = scanner.read_calibration(&parts)?;
        (scanner.model(), calibration, Reading::take(&*scanner))
    };
    // A recording without its temperature is still useful.
    let temperature = match temperature {
        Ok(reading) => {
            reading.print();
            calibration.extend(reading.files);
            Some(reading.now.inside())
        }
        Err(error) => {
            println!("Warning: recording without a temperature: {error:#}");
            None
        }
    };

    let live = Live::start(camera, model)?;
    let settings = live.camera.settings();
    let mut writer = SessionWriter::create(&folder, model, settings, temperature, &calibration)?;
    let start = Instant::now();
    let mut summary = Summary::default();
    let result = loop {
        if start.elapsed() >= Duration::from_secs(seconds) {
            break Ok(());
        }
        let step = live.next().and_then(|raw| {
            writer.write(&raw)?;
            summary.add(&raw, &model.stereo_frame(&raw)?);
            Ok(())
        });
        if step.is_err() {
            break step;
        }
    };
    // Laser off before waiting for the disk.
    drop(live);
    let gigabytes = writer.bytes() as f64 / 1e9;
    writer.finish()?;
    summary.print();
    println!("Saved {gigabytes:.2} GB to {}", folder.display());
    result
}

pub fn replay(folder: &Path, real_time: bool) -> Result<()> {
    let pace = if real_time {
        Pace::RealTime
    } else {
        Pace::OnRequest
    };
    let mut reader = SessionReader::open(folder, pace, recorded_model)?;
    println!("Scanner: {}", reader.model().name());
    println!("Settings: {}", reader.info().settings.join(", "));
    if let Some(temperature) = reader.info().temperature {
        println!("Scanner temperature: {temperature:.1} C inside");
    }
    let start = Instant::now();
    let mut summary = Summary::default();
    while let Some(raw) = reader.next_frame(FRAME_TIMEOUT)? {
        summary.add(&raw, &reader.model().stereo_frame(&raw)?);
    }
    summary.print();
    println!("Played in {:.1} s", start.elapsed().as_secs_f64());
    Ok(())
}
