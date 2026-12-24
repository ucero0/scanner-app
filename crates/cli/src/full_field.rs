//! Saves and checks single Full-field HD frames (stories H-01 and H-02).

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use anyhow::{Context, Result};
use device_api::{DepthFrame, DepthSize, FullFieldBrightness, Model, Photo, RawFrame, Scanners};
use fusion::write_colored_ply;
use image::{ExtendedColorType, save_buffer};
use scanning::{DepthCalibration, ShotCamera, ShotNews, Shots, Watcher, full_field};

use crate::video::{check_laser_allowed, watch_for_interrupt};

pub fn save_frames(
    scanners: Arc<dyn Scanners>,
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
    let model = scanners.connected_model()?;
    let calibration = with_color
        .then(|| DepthCalibration::read(&*scanners, model))
        .transpose()?
        .map(|(calibration, _)| calibration);
    let watcher = Watcher {
        is_wanted: &|| !interrupted.load(Ordering::Relaxed),
        report: &|news| match news {
            ShotNews::WaitingForVideo => {
                println!("Waiting for a frame. The first one can take 15 seconds.");
            }
            ShotNews::NoAnswer => println!("A shot got no answer"),
        },
    };
    let mut camera = ShotCamera::open(scanners, model, size, brightness, with_color, watcher)?;
    let start = Instant::now();
    let mut frames = Vec::new();
    let result = (0..count).try_for_each(|_| {
        let raw = camera.depth()?;
        println!(
            "Frame {} after {:.1} s",
            raw.number,
            start.elapsed().as_secs_f64()
        );
        frames.push(raw);
        anyhow::Ok(())
    });
    let photo = if with_color && result.is_ok() {
        camera.photo().map(Some).map_err(anyhow::Error::from)
    } else {
        Ok(None)
    };
    // Laser off before the slower work of saving.
    drop(camera);
    for raw in &frames {
        save(folder, model, raw, size)?;
    }
    println!("Saved {} frame(s) to {}", frames.len(), folder.display());
    result?;
    if let (Some(calibration), Some(photo), Some(raw)) = (&calibration, photo?, frames.last()) {
        save_colored(folder, model, raw, &photo, calibration)?;
    }
    Ok(())
}

fn save_colored(
    folder: &Path,
    model: Model,
    raw: &RawFrame,
    photo: &RawFrame,
    calibration: &DepthCalibration,
) -> Result<()> {
    let picture: Photo = full_field(model)?.photo(photo)?;
    let path = folder.join("photo.png");
    let (width, height) = (picture.width as u32, picture.height() as u32);
    let color = ExtendedColorType::Rgb8;
    save_buffer(&path, picture.pixels.as_flattened(), width, height, color)
        .with_context(|| format!("could not write {}", path.display()))?;

    let colored = calibration.color_shot(raw, photo)?;
    let path = folder.join("colored.ply");
    write_colored_ply(&path, &colored.points, &[])
        .with_context(|| format!("could not write {}", path.display()))?;
    println!(
        "Saved {} coloured points to {}; the photo does not show {} others",
        colored.points.len(),
        path.display(),
        colored.hidden
    );
    Ok(())
}

fn save(folder: &Path, model: Model, raw: &RawFrame, size: DepthSize) -> Result<()> {
    let name = format!("{:06}", raw.number);
    // First, and as it came: a frame with an unexpected layout is worth the most.
    fs::write(folder.join(format!("{name}.bin")), &raw.data)?;
    let frame = full_field(model)?.depth_frame(size, raw)?;

    let bytes: Vec<u8> = frame.depth.iter().flat_map(|d| d.to_ne_bytes()).collect();
    let save_png = |label, pixels: &[u8], color| {
        let path = folder.join(format!("{name}-{label}.png"));
        let (width, height) = (frame.width as u32, frame.height() as u32);
        save_buffer(&path, pixels, width, height, color)
            .with_context(|| format!("could not write {}", path.display()))
    };
    save_png("depth", &bytes, ExtendedColorType::L16)?;
    for (label, pixels) in &frame.infrared {
        save_png(label, pixels, ExtendedColorType::L8)?;
    }

    let header: String = frame.header.iter().map(|b| format!("{b:02x}")).collect();
    let report = report(&frame);
    println!("Frame {name}:\n{report}");
    let time = raw.time.as_secs_f64();
    let text = format!("time {time:.4} s\n{report}\nheader {header}\n");
    fs::write(folder.join(format!("{name}.txt")), text)?;
    Ok(())
}

fn report(frame: &DepthFrame) -> String {
    let depth = &frame.depth;
    let mut known: Vec<_> = depth.iter().copied().filter(|&d| d > 0).collect();
    if known.is_empty() {
        return "no pixel has a depth".into();
    }
    known.sort_unstable();
    let share = 100.0 * known.len() as f64 / depth.len() as f64;
    let at = |percent: usize| f64::from(known[(known.len() - 1) * percent / 100]) * frame.step_mm;
    let repeated =
        repeated_blocks(depth, frame.width).map_or("unknown".into(), |s| format!("{s:.1} %"));
    format!(
        "pixels with a depth: {share:.1} %\n\
         depth, if one step is {} mm: middle {:.2} mm, 90 % between {:.2} and {:.2} mm\n\
         2x2 blocks with four equal depths: {repeated} (near 100 % means the image \
         was only enlarged)",
        frame.step_mm,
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
    use std::time::Duration;

    use device::default_model;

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
            save(folder.path(), default_model(), &raw, size).unwrap();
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
        let raw = raw(vec![1; 10]);
        assert!(save(folder.path(), default_model(), &raw, DepthSize::Full).is_err());
        let copy = fs::read(folder.path().join("000007.bin")).unwrap();
        assert_eq!(copy, [1; 10]);
    }

    #[test]
    fn tells_enlarged_depth_from_real_detail() {
        for (width, height) in [(1600, 1200), (800, 600)] {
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
            let frame = DepthFrame {
                width,
                depth: empty,
                step_mm: 0.01,
                marker_images: [&[], &[]],
                infrared: Vec::new(),
                header: &[],
            };
            assert_eq!(report(&frame), "no pixel has a depth");
        }
    }
}
