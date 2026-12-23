//! Saves and checks single Full-field HD frames (stories H-01 and H-02).

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use calibration::{ColorCalibration, StereoCalibration};
use device::{
    ColorFrame, DepthFrame, DepthSize, FullFieldBrightness, InfraredImage, RawFrame, ReadableFile,
    Scanner, VideoError,
};
use fusion::write_colored_ply;
use image::{ExtendedColorType, save_buffer};
use scanning::{ColorCamera, LaserCamera, color_points};

use crate::video::{check_laser_allowed, watch_for_interrupt};

/// Revo Scan often waits 13 to 15 seconds for the first frame, and gives up
/// after 20.
const FRAME_TIMEOUT: Duration = Duration::from_secs(20);
/// A shot takes about 0.7 seconds. Some get no answer, and Revo Scan asks again
/// after 1 to 2 seconds.
const SHOT_TIMEOUT: Duration = Duration::from_secs(2);
const SHOT_TRIES: u32 = 5;
/// How soon Ctrl+C is noticed.
const POLL: Duration = Duration::from_millis(250);

pub fn save_frames(
    folder: &Path,
    count: u32,
    size: DepthSize,
    brightness: FullFieldBrightness,
    with_color: bool,
    allow_laser: bool,
) -> Result<()> {
    check_laser_allowed(allow_laser)?;
    // Made before the camera opens, so that a bad folder never costs a test.
    // An existing one is refused, because it may hold an earlier test.
    fs::create_dir(folder)
        .with_context(|| format!("could not create a new folder {}", folder.display()))?;
    let interrupted = watch_for_interrupt()?;
    let calibration = with_color.then(CalibrationFiles::read).transpose()?;
    let mut camera = LaserCamera::open_depth(size)
        .context("could not open Full-field HD video; `scanner formats` lists what is offered")?;
    println!("Waiting for a frame. The first one can take 15 seconds.");
    let start = Instant::now();
    wait_for_frame(|t| camera.next_frame(t), FRAME_TIMEOUT, &interrupted)?;
    println!("Video runs after {:.1} s", start.elapsed().as_secs_f64());
    let color = match calibration {
        Some(calibration) => Some(Color {
            calibration,
            camera: ColorCamera::open().context("could not open the colour camera")?,
        }),
        None => None,
    };
    camera.light_full_field(size, brightness)?;
    let mut frames = Vec::new();
    let result: Result<()> = (0..count).try_for_each(|_| {
        let raw = match size {
            DepthSize::Small => {
                wait_for_frame(|t| camera.next_frame(t), FRAME_TIMEOUT, &interrupted)?
            }
            DepthSize::Full => repeat_unanswered(|| {
                camera.take_shot()?;
                wait_for_frame(|t| camera.next_frame(t), SHOT_TIMEOUT, &interrupted)
            })?,
        };
        println!(
            "Frame {} after {:.1} s",
            raw.number,
            start.elapsed().as_secs_f64()
        );
        frames.push(raw);
        Ok(())
    });
    let photo = match (&result, &color) {
        (Ok(()), Some(color)) => {
            Some(take_photo(&mut camera, &color.camera, &interrupted)).transpose()
        }
        _ => Ok(None),
    };
    // Laser off before the slower work of saving.
    drop(camera);
    for raw in &frames {
        save(folder, raw, size)?;
    }
    println!("Saved {} frame(s) to {}", frames.len(), folder.display());
    result?;
    if let (Some(color), Some(photo), Some(raw)) = (&color, photo?, frames.last()) {
        save_colored(folder, raw, &photo, &color.calibration)?;
    }
    Ok(())
}

/// What is needed to give the points a colour.
struct Color {
    calibration: CalibrationFiles,
    camera: ColorCamera,
}

struct CalibrationFiles {
    stereo: StereoCalibration,
    color: ColorCalibration,
}

impl CalibrationFiles {
    fn read() -> Result<Self> {
        let scanner = Scanner::connect()?;
        let stereo = scanner.read_file(ReadableFile::StereoCalibration)?;
        let text = str::from_utf8(&stereo).context("the calibration is not text")?;
        let stereo = StereoCalibration::from_yaml(text)?;
        stereo.check_serial(scanner.serial())?;
        let color = ColorCalibration::from_files(
            &scanner.read_file(ReadableFile::ColorCamera)?,
            &scanner.read_file(ReadableFile::ColorDistortion)?,
            &scanner.read_file(ReadableFile::ColorPosition)?,
        )?;
        Ok(Self { stereo, color })
    }
}

/// Takes a photo without the blue light, whose stripes would cover the colours.
/// The scanner only takes one together with a shot, whose depth is not used.
fn take_photo(
    camera: &mut LaserCamera,
    color: &ColorCamera,
    interrupted: &AtomicBool,
) -> Result<RawFrame> {
    camera.set_light(false)?;
    repeat_unanswered(|| {
        color.skip_waiting_photos();
        camera.take_shot()?;
        wait_for_frame(|t| color.next_photo(t), SHOT_TIMEOUT, interrupted)
    })
}

fn save_colored(
    folder: &Path,
    raw: &RawFrame,
    photo: &RawFrame,
    calibration: &CalibrationFiles,
) -> Result<()> {
    let pixels = ColorFrame::new(photo)?.to_rgb();
    let path = folder.join("photo.png");
    let (width, height) = (ColorFrame::WIDTH as u32, ColorFrame::HEIGHT as u32);
    save_buffer(
        &path,
        pixels.as_flattened(),
        width,
        height,
        ExtendedColorType::Rgb8,
    )
    .with_context(|| format!("could not write {}", path.display()))?;

    let size = DepthSize::Full;
    let depth = DepthFrame::new(raw, size)?.depth();
    let depth = depth
        .iter()
        .map(|&d| (d > 0).then(|| f64::from(d) * DepthFrame::STEP_MM));
    let projection = &calibration.stereo.rectified_left;
    let colored = color_points(depth, size.width(), projection, &calibration.color, &pixels);
    let path = folder.join("colored.ply");
    write_colored_ply(&path, &colored.points)
        .with_context(|| format!("could not write {}", path.display()))?;
    println!(
        "Saved {} coloured points to {}; the photo does not show {} others",
        colored.points.len(),
        path.display(),
        colored.hidden
    );
    Ok(())
}

/// Asks again when a shot gives no frame, as Revo Scan does (story H-01).
fn repeat_unanswered(mut shoot: impl FnMut() -> Result<RawFrame>) -> Result<RawFrame> {
    for _ in 0..SHOT_TRIES {
        match shoot() {
            Err(error) if is_stalled(&error) => println!("A shot got no answer"),
            result => return result,
        }
    }
    bail!("the scanner did not answer {SHOT_TRIES} shots; start again")
}

fn is_stalled(error: &anyhow::Error) -> bool {
    matches!(error.downcast_ref(), Some(VideoError::Stalled(_)))
}

fn wait_for_frame(
    mut next: impl FnMut(Duration) -> Result<RawFrame, VideoError>,
    limit: Duration,
    interrupted: &AtomicBool,
) -> Result<RawFrame> {
    let start = Instant::now();
    loop {
        if interrupted.load(Ordering::Relaxed) {
            bail!("stopped with Ctrl+C");
        }
        match next(POLL.min(limit)) {
            Err(VideoError::Stalled(_)) if start.elapsed() < limit => {}
            Err(VideoError::Stalled(_)) => return Err(VideoError::Stalled(limit).into()),
            result => return Ok(result?),
        }
    }
}

fn save(folder: &Path, raw: &RawFrame, size: DepthSize) -> Result<()> {
    let name = format!("{:06}", raw.number);
    // First, and as it came: a frame with an unexpected layout is worth the most.
    fs::write(folder.join(format!("{name}.bin")), &raw.data)?;
    let frame = DepthFrame::new(raw, size)?;
    let depth = frame.depth();

    let bytes: Vec<u8> = depth.iter().flat_map(|d| d.to_ne_bytes()).collect();
    let save_png = |label, pixels: &[u8], color| {
        let path = folder.join(format!("{name}-{label}.png"));
        let (width, height) = (size.width() as u32, size.height() as u32);
        save_buffer(&path, pixels, width, height, color)
            .with_context(|| format!("could not write {}", path.display()))
    };
    save_png("depth", &bytes, ExtendedColorType::L16)?;
    for image in InfraredImage::ALL {
        let label = match image {
            InfraredImage::Left => "left",
            InfraredImage::Right => "right",
            InfraredImage::OriginalLeft => "original-left",
            InfraredImage::OriginalRight => "original-right",
        };
        save_png(label, frame.infrared(image), ExtendedColorType::L8)?;
    }

    let header: String = frame.header().iter().map(|b| format!("{b:02x}")).collect();
    let report = report(&depth, size);
    println!("Frame {name}:\n{report}");
    let time = raw.time.as_secs_f64();
    let text = format!("time {time:.4} s\n{report}\nheader {header}\n");
    fs::write(folder.join(format!("{name}.txt")), text)?;
    Ok(())
}

fn report(depth: &[u16], size: DepthSize) -> String {
    let mut known: Vec<_> = depth.iter().copied().filter(|&d| d > 0).collect();
    if known.is_empty() {
        return "no pixel has a depth".into();
    }
    known.sort_unstable();
    let share = 100.0 * known.len() as f64 / depth.len() as f64;
    let at =
        |percent: usize| f64::from(known[(known.len() - 1) * percent / 100]) * DepthFrame::STEP_MM;
    let repeated =
        repeated_blocks(depth, size.width()).map_or("unknown".into(), |s| format!("{s:.1} %"));
    format!(
        "pixels with a depth: {share:.1} %\n\
         depth, if one step is {} mm: middle {:.2} mm, 90 % between {:.2} and {:.2} mm\n\
         2x2 blocks with four equal depths: {repeated} (near 100 % means the image \
         was only enlarged)",
        DepthFrame::STEP_MM,
        at(50),
        at(5),
        at(95),
    )
}

/// How many of the 2x2 blocks with known depth hold one value, in percent. A
/// smaller image that was only enlarged by repeating pixels gives 100.
fn repeated_blocks(depth: &[u16], width: usize) -> Option<f64> {
    let (mut known, mut equal) = (0_u32, 0_u32);
    for rows in depth.chunks_exact(2 * width) {
        let (top, bottom) = rows.split_at(width);
        for ([a, b], [c, d]) in top.as_chunks().0.iter().zip(bottom.as_chunks().0) {
            let block = [*a, *b, *c, *d];
            if !block.contains(&0) {
                known += 1;
                equal += u32::from(block.iter().all(|&d| d == block[0]));
            }
        }
    }
    (known > 0).then(|| 100.0 * f64::from(equal) / f64::from(known))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(data: Vec<u8>) -> RawFrame {
        RawFrame {
            number: 7,
            time: Duration::ZERO,
            data,
        }
    }

    #[test]
    fn saves_every_image_and_the_raw_frame() {
        for (size, width, height) in [(DepthSize::Full, 1600, 1200), (DepthSize::Small, 800, 600)] {
            let folder = tempfile::tempdir().unwrap();
            let pixels = (width * height) as usize;
            let mut data = 30_000_u16.to_le_bytes().repeat(pixels);
            for value in 1..=4 {
                data.extend(vec![value; pixels]);
            }
            let raw = raw(data);
            save(folder.path(), &raw, size).unwrap();
            let file = |end: &str| folder.path().join(format!("000007{end}"));
            let open = |label| image::open(file(&format!("-{label}.png"))).unwrap();
            let depth = open("depth").into_luma16();
            assert_eq!(depth.dimensions(), (width, height));
            assert_eq!(depth.get_pixel(width - 1, height - 1).0, [30_000]);
            let labels = ["left", "right", "original-left", "original-right"];
            for (label, value) in labels.into_iter().zip(1..) {
                assert_eq!(open(label).into_luma8().get_pixel(5, 5).0, [value]);
            }
            assert!(fs::read(file(".bin")).unwrap() == raw.data);
            let text = fs::read_to_string(file(".txt")).unwrap();
            assert!(text.contains("middle 300.00 mm"), "{text}");
        }
    }

    #[test]
    fn keeps_a_frame_with_an_unexpected_size() {
        let folder = tempfile::tempdir().unwrap();
        assert!(save(folder.path(), &raw(vec![1; 10]), DepthSize::Full).is_err());
        let copy = fs::read(folder.path().join("000007.bin")).unwrap();
        assert_eq!(copy, [1; 10]);
    }

    #[test]
    fn tells_enlarged_depth_from_real_detail() {
        for size in [DepthSize::Full, DepthSize::Small] {
            let (width, height) = (size.width(), size.height());
            let build = |value: fn(usize, usize) -> usize| -> Vec<u16> {
                let pixels = 0..width * height;
                pixels.map(|i| value(i % width, i / width) as u16).collect()
            };
            let enlarged = build(|x, y| 20_000 + x / 2 + y / 2);
            assert_eq!(repeated_blocks(&enlarged, width), Some(100.0));
            let detailed = build(|x, y| 20_000 + x + y);
            assert_eq!(repeated_blocks(&detailed, width), Some(0.0));
            let empty = build(|_, _| 0);
            assert_eq!(repeated_blocks(&empty, width), None);
            assert_eq!(report(&empty, size), "no pixel has a depth");
        }
    }

    #[test]
    fn waits_through_silence_but_not_forever() {
        let go_on = AtomicBool::new(false);
        let mut calls = 0;
        let late = |t| {
            calls += 1;
            if calls < 3 {
                Err(VideoError::Stalled(t))
            } else {
                Ok(raw(vec![]))
            }
        };
        assert!(wait_for_frame(late, FRAME_TIMEOUT, &go_on).is_ok());

        let limit = Duration::from_millis(1);
        let silent = |t| {
            std::thread::sleep(t);
            Err(VideoError::Stalled(t))
        };
        let error = wait_for_frame(silent, limit, &go_on).unwrap_err();
        assert!(matches!(error.downcast_ref(), Some(VideoError::Stalled(t)) if *t == limit));
        let error = wait_for_frame(|_| Err(VideoError::Ended), limit, &go_on).unwrap_err();
        assert!(matches!(error.downcast_ref(), Some(VideoError::Ended)));
    }

    #[test]
    fn repeats_only_unanswered_shots() {
        let mut calls = 0;
        let result = repeat_unanswered(|| {
            calls += 1;
            if calls < SHOT_TRIES {
                bail!(VideoError::Stalled(SHOT_TIMEOUT));
            }
            Ok(raw(vec![]))
        });
        assert!(result.is_ok());

        for (error, tries) in [
            (VideoError::Stalled(SHOT_TIMEOUT), SHOT_TRIES),
            (VideoError::Ended, 1),
        ] {
            let mut error = Some(error);
            let mut calls = 0;
            let result = repeat_unanswered(|| {
                calls += 1;
                bail!(error.take().unwrap_or(VideoError::Stalled(SHOT_TIMEOUT)));
            });
            assert!(result.is_err());
            assert_eq!(calls, tries);
        }
    }

    #[test]
    fn stops_on_interrupt_without_reading_on() {
        let next = |_| panic!("no frame may be read");
        assert!(wait_for_frame(next, FRAME_TIMEOUT, &AtomicBool::new(true)).is_err());
    }
}
