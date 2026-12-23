//! Reads `metroExtra.bin`: where each laser line of a pattern can appear
//! (story X-01).
//!
//! Every line is a sheet of light. On one rectified row, the place in the left
//! image therefore decides the place in the right image. The file stores that
//! as a curve for each line, in bands of rows. Layout, all little-endian:
//!
//! | Bytes | Contents |
//! |---|---|
//! | 34 | Serial number, date and time, two bytes of unknown meaning |
//! | 10 | Block header: its own size (2), block size (2), unknown (1), lines (1), unknown (1), number of the block (1), unknown (2) |
//! | ... | Per line 384 bytes: 5 bands, then 8 numbers with the ends of the line |
//!
//! A band has 8 numbers of 64 bits: first row, last row and six factors.
//! Blocks 0 and 1 are the two directions of the cross, block 2 is the parallel
//! lines. Each lists all lines from left to right image, and then again from
//! right to left. Block 3 is the single line, in another form that we don't
//! need.

use nalgebra::Point2;

use crate::CalibrationError;

const FILE_HEADER: usize = 34;
const BLOCK_HEADER: usize = 10;
const BANDS: usize = 5;
const BAND_ROWS: f64 = 240.0;
const BAND_NUMBERS: usize = 8;
const NUMBER: usize = 8;
const LINE_BYTES: usize = (BANDS + 1) * BAND_NUMBERS * NUMBER;
/// The file counts pixels from their edge, and we count from their middle.
const PIXEL_SHIFT: f64 = 0.5;

/// One laser line of a pattern.
#[derive(Debug, Clone, PartialEq)]
pub struct LaserLine {
    /// Factors for x², xy, y², x, y and 1.
    bands: [[f64; 6]; BANDS],
}

impl LaserLine {
    /// A line whose place in the right image is `slope` times the place in the
    /// left one, plus `shift`, on every row. For tests.
    pub fn straight(slope: f64, shift: f64) -> Self {
        let one = shift + PIXEL_SHIFT - slope * PIXEL_SHIFT;
        Self {
            bands: [[0.0, 0.0, 0.0, slope, 0.0, one]; BANDS],
        }
    }

    /// Where this line is in the right image, if it passes through this place
    /// in the left image. Both are rectified, and on the same row.
    pub fn right_x(&self, left: Point2<f64>) -> f64 {
        let (x, y) = (left.x + PIXEL_SHIFT, left.y + PIXEL_SHIFT);
        let band = (y / BAND_ROWS).clamp(0.0, (BANDS - 1) as f64) as usize;
        let [xx, xy, yy, x1, y1, one] = self.bands[band];
        (xx * x + xy * y + x1) * x + (yy * y + y1) * y + one - PIXEL_SHIFT
    }
}

/// The lines of the patterns that have more than one.
#[derive(Debug, Clone, PartialEq)]
pub struct LaserLines {
    /// The two directions, which the scanner shows in turn.
    pub cross: [Vec<LaserLine>; 2],
    pub parallel: Vec<LaserLine>,
}

impl LaserLines {
    pub fn from_bytes(file: &[u8]) -> Result<Self, CalibrationError> {
        let mut rest = file.get(FILE_HEADER..).ok_or(DAMAGED)?;
        let mut next = |number| {
            let (lines, after) = read_block(rest, number)?;
            rest = after;
            Ok(lines)
        };
        Ok(Self {
            cross: [next(0)?, next(1)?],
            parallel: next(2)?,
        })
    }
}

const DAMAGED: CalibrationError = CalibrationError::Invalid("metroExtra.bin");

/// Returns the lines of a block, and the bytes after it.
fn read_block(bytes: &[u8], number: u8) -> Result<(Vec<LaserLine>, &[u8]), CalibrationError> {
    let (header, rest) = bytes.split_at_checked(BLOCK_HEADER).ok_or(DAMAGED)?;
    let size = usize::from(u16::from_le_bytes([header[2], header[3]]));
    let count = usize::from(header[5]);
    let is_known = usize::from(u16::from_le_bytes([header[0], header[1]])) == BLOCK_HEADER
        && header[7] == number
        && count > 0
        && size == 2 * count * LINE_BYTES;
    if !is_known {
        return Err(DAMAGED);
    }
    let (block, after) = rest.split_at_checked(size).ok_or(DAMAGED)?;
    let from_left = block.as_chunks::<LINE_BYTES>().0.iter().take(count);
    let lines: Result<_, _> = from_left.map(|line| read_line(line)).collect();
    Ok((lines?, after))
}

fn read_line(bytes: &[u8]) -> Result<LaserLine, CalibrationError> {
    let mut numbers = bytes.as_chunks::<NUMBER>().0.iter().copied();
    let mut next = || {
        let number = numbers.next().map(f64::from_le_bytes);
        number.filter(|n| n.is_finite()).ok_or(DAMAGED)
    };
    let mut bands = [[0.0; 6]; BANDS];
    for (index, band) in bands.iter_mut().enumerate() {
        let first = index as f64 * BAND_ROWS;
        if next()? != first || next()? != first + BAND_ROWS {
            return Err(DAMAGED);
        }
        for factor in band {
            *factor = next()?;
        }
    }
    Ok(LaserLine { bands })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file whose line number n of block b has the constant 1000 b + n, plus
    /// 0.25 for each band.
    fn file() -> Vec<u8> {
        let mut file = vec![7; FILE_HEADER];
        for (block, count) in [(0_u8, 17_u8), (1, 17), (2, 15)] {
            let size = (2 * usize::from(count) * LINE_BYTES) as u16;
            let [low, high] = size.to_le_bytes();
            file.extend([10, 0, low, high, 1, count, 0x30, block, 2, 4]);
            for line in 0..2 * count {
                for band in 0..BANDS {
                    let first = band as f64 * BAND_ROWS;
                    let one = f64::from(block) * 1e3 + f64::from(line) + band as f64 * 0.25;
                    let numbers = [
                        first,
                        first + BAND_ROWS,
                        0.001,
                        0.002,
                        0.003,
                        -1.5,
                        0.5,
                        one,
                    ];
                    file.extend(numbers.iter().flat_map(|n| n.to_le_bytes()));
                }
                file.extend([0; BAND_NUMBERS * NUMBER]);
            }
        }
        // The single line, which is not read.
        file.extend([1; 234]);
        file
    }

    #[test]
    fn reads_every_line_and_uses_the_band_of_the_row() {
        let lines = LaserLines::from_bytes(&file()).unwrap();
        assert_eq!(lines.cross.each_ref().map(Vec::len), [17, 17]);
        assert_eq!(lines.parallel.len(), 15);
        // x = 100 and y = 300 as the file counts them.
        let curve = 0.001 * 1e4 + 0.002 * 3e4 + 0.003 * 9e4 - 1.5 * 100.0 + 0.5 * 300.0;
        let found = lines.cross[1][3].right_x(Point2::new(99.5, 299.5));
        assert!((found - (curve + 1003.25 - 0.5)).abs() < 1e-9, "{found}");
        // Rows just outside the image use the nearest band.
        let constant = |y| lines.parallel[0].right_x(Point2::new(-0.5, y));
        assert!((constant(-0.5) - 1999.5).abs() < 1e-9);
        let below = 0.003 * 1210.0 * 1210.0 + 0.5 * 1210.0 + 2001.0 - 0.5;
        assert!((constant(1209.5) - below).abs() < 1e-9);
    }

    #[test]
    fn damaged_files_are_refused() {
        let good = file();
        for length in [0, FILE_HEADER, FILE_HEADER + 9, 5_000, 30_000] {
            assert_eq!(LaserLines::from_bytes(&good[..length]), Err(DAMAGED));
        }
        // Block size, number of lines, block number, first row, a factor.
        for place in [36, 39, 41, 51, 67] {
            let mut bad = good.clone();
            bad[place] = 0xff;
            bad[place - 1] = 0xf8;
            assert_eq!(LaserLines::from_bytes(&bad), Err(DAMAGED), "{place}");
        }
    }
}
