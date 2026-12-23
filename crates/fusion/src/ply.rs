//! Point clouds as PLY files (stories L-06 and M-06).

use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::Path;

use nalgebra::{Point3, Vector3};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CloudPoint {
    /// In millimetres.
    pub position: Point3<f32>,
    /// The frame of the recording it came from; 0 when unknown.
    pub frame: u32,
    /// From the cameras to the point, in millimetres; 0 when unknown.
    pub distance: f32,
    /// Direction from the point to the scanner, of length one. It tells the
    /// outside of a surface from its inside. Zero when unknown.
    pub to_scanner: Vector3<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColoredPoint {
    /// In millimetres.
    pub position: Point3<f32>,
    /// Red, green and blue.
    pub color: [u8; 3],
    /// As in [`CloudPoint`].
    pub to_scanner: Vector3<f32>,
}

#[derive(Debug, Error)]
pub enum PlyError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("this is not a PLY file")]
    NotPly,
    #[error("this kind of PLY file is not supported: {0}")]
    Unsupported(&'static str),
    #[error("the PLY file is damaged: {0}")]
    Damaged(&'static str),
}

/// Our own names, which other programs skip.
const DIRECTION: [&str; 3] = ["scanner_x", "scanner_y", "scanner_z"];
const TO_SCANNER: &str =
    "property float scanner_x\nproperty float scanner_y\nproperty float scanner_z\n";

pub fn write_ply(path: &Path, points: &[CloudPoint]) -> Result<(), PlyError> {
    let mut file = BufWriter::new(File::create(path)?);
    write!(
        file,
        "ply\nformat binary_little_endian 1.0\ncomment millimetres\nelement vertex {}\n\
         property float x\nproperty float y\nproperty float z\nproperty uint frame\n\
         property float distance\n{TO_SCANNER}end_header\n",
        points.len()
    )?;
    for point in points {
        write_floats(&mut file, &point.position.coords)?;
        file.write_all(&point.frame.to_le_bytes())?;
        file.write_all(&point.distance.to_le_bytes())?;
        write_floats(&mut file, &point.to_scanner)?;
    }
    Ok(file.flush()?)
}

/// The usual layout for coloured points, which other programs show in colour.
pub fn write_colored_ply(path: &Path, points: &[ColoredPoint]) -> Result<(), PlyError> {
    let mut file = BufWriter::new(File::create(path)?);
    write!(
        file,
        "ply\nformat binary_little_endian 1.0\ncomment millimetres\nelement vertex {}\n\
         property float x\nproperty float y\nproperty float z\nproperty uchar red\n\
         property uchar green\nproperty uchar blue\n{TO_SCANNER}end_header\n",
        points.len()
    )?;
    for point in points {
        write_floats(&mut file, &point.position.coords)?;
        file.write_all(&point.color)?;
        write_floats(&mut file, &point.to_scanner)?;
    }
    Ok(file.flush()?)
}

fn write_floats(file: &mut impl Write, values: &Vector3<f32>) -> io::Result<()> {
    values
        .iter()
        .try_for_each(|value| file.write_all(&value.to_le_bytes()))
}

/// Reads binary little-endian files, from this app or another. Points that are
/// not finite are left out.
pub fn read_ply(path: &Path) -> Result<Vec<CloudPoint>, PlyError> {
    parse(&fs::read(path)?)
}

const HEADER_END: &[u8] = b"end_header\n";

fn parse(file: &[u8]) -> Result<Vec<CloudPoint>, PlyError> {
    if !file.starts_with(b"ply") {
        return Err(PlyError::NotPly);
    }
    let end = file
        .windows(HEADER_END.len())
        .position(|w| w == HEADER_END)
        .ok_or(PlyError::Damaged("its header has no end"))?;
    let header =
        str::from_utf8(&file[..end]).map_err(|_| PlyError::Damaged("its header is not text"))?;
    let layout = Layout::parse(header)?;
    let size = layout
        .count
        .checked_mul(layout.stride)
        .ok_or(PlyError::Damaged("it claims too many points"))?;
    let body = file[end + HEADER_END.len()..]
        .get(..size)
        .ok_or(PlyError::Damaged("points are missing at the end"))?;
    let points = body.chunks_exact(layout.stride).map(|p| layout.read(p));
    Ok(points
        .filter(|p| p.position.iter().all(|v| v.is_finite()))
        .collect())
}

/// Where the values we use are inside one point.
struct Layout {
    count: usize,
    stride: usize,
    position: [usize; 3],
    frame: Option<usize>,
    distance: Option<usize>,
    to_scanner: [Option<usize>; 3],
}

impl Layout {
    fn parse(header: &str) -> Result<Self, PlyError> {
        let mut count = None;
        let mut stride = 0;
        let mut position = [None; 3];
        let mut frame = None;
        let mut distance = None;
        let mut to_scanner = [None; 3];
        for line in header.lines() {
            let words: Vec<_> = line.split_whitespace().collect();
            match words[..] {
                ["format", "binary_little_endian", _] => {}
                ["format", ..] => return Err(PlyError::Unsupported("it is not binary")),
                ["element", "vertex", number] => {
                    let number = number.parse();
                    count = Some(number.map_err(|_| PlyError::Damaged("bad number of points"))?);
                }
                // Points come first, so whatever follows them can be skipped.
                ["element", ..] if count.is_some() => break,
                ["element", ..] => {
                    return Err(PlyError::Unsupported("points are not first"));
                }
                ["property", "list", ..] => {
                    return Err(PlyError::Unsupported("points contain lists"));
                }
                ["property", kind, name] => {
                    let is_float = matches!(kind, "float" | "float32");
                    let direction = DIRECTION.iter().position(|a| *a == name);
                    let axis = ["x", "y", "z"].iter().position(|a| *a == name);
                    match axis {
                        Some(axis) if is_float => position[axis] = Some(stride),
                        Some(_) => {
                            return Err(PlyError::Unsupported("positions are not 32-bit"));
                        }
                        None if name == "frame" && matches!(kind, "uint" | "uint32") => {
                            frame = Some(stride);
                        }
                        None if name == "distance" && is_float => distance = Some(stride),
                        None => {
                            if let Some(axis) = direction.filter(|_| is_float) {
                                to_scanner[axis] = Some(stride);
                            }
                        }
                    }
                    stride += size_of_kind(kind)?;
                }
                _ => {}
            }
        }
        let [Some(x), Some(y), Some(z)] = position else {
            return Err(PlyError::Unsupported("it has no 3D points"));
        };
        Ok(Self {
            count: count.ok_or(PlyError::Unsupported("it has no 3D points"))?,
            stride,
            position: [x, y, z],
            frame,
            distance,
            to_scanner,
        })
    }

    fn read(&self, point: &[u8]) -> CloudPoint {
        let bytes = |at: usize| [point[at], point[at + 1], point[at + 2], point[at + 3]];
        let float = |at: usize| f32::from_le_bytes(bytes(at));
        let distance = self.distance.map(float);
        let to_scanner = Vector3::from(self.to_scanner.map(|at| at.map_or(0.0, float)));
        let is_direction = (to_scanner.norm() - 1.0).abs() < 0.01;
        CloudPoint {
            position: Point3::from(self.position.map(float)),
            frame: self.frame.map_or(0, |at| u32::from_le_bytes(bytes(at))),
            distance: distance.filter(|d| d.is_finite()).unwrap_or(0.0),
            to_scanner: if is_direction {
                to_scanner
            } else {
                Vector3::zeros()
            },
        }
    }
}

fn size_of_kind(kind: &str) -> Result<usize, PlyError> {
    Ok(match kind {
        "char" | "uchar" | "int8" | "uint8" => 1,
        "short" | "ushort" | "int16" | "uint16" => 2,
        "int" | "uint" | "float" | "int32" | "uint32" | "float32" => 4,
        "double" | "float64" => 8,
        _ => return Err(PlyError::Unsupported("it has an unknown number type")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn points() -> Vec<CloudPoint> {
        let point = |i: u32| CloudPoint {
            position: Point3::new(i as f32 * 0.1, -3.5, 1e-3 * i as f32),
            frame: i,
            distance: 200.0 + i as f32,
            to_scanner: Vector3::new(0.0, 0.6, -0.8),
        };
        (0..100).map(point).collect()
    }

    #[test]
    fn reads_what_it_writes() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("cloud.ply");
        write_ply(&path, &points()).unwrap();
        assert_eq!(read_ply(&path).unwrap(), points());
        write_ply(&path, &[]).unwrap();
        assert_eq!(read_ply(&path).unwrap(), []);
    }

    #[test]
    fn colored_points_keep_their_place_and_color() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("color.ply");
        let point = |i: u8| ColoredPoint {
            position: Point3::new(f32::from(i), 2.0, 3.0),
            color: [i, 20, 30],
            to_scanner: Vector3::x(),
        };
        write_colored_ply(&path, &[point(1), point(2)]).unwrap();
        let read = read_ply(&path).unwrap();
        assert_eq!([read[0].position.x, read[1].position.x], [1.0, 2.0]);
        assert_eq!(read[1].to_scanner, Vector3::x());
        let file = fs::read(&path).unwrap();
        assert!(file[..file.len() - 12].ends_with(&[2, 20, 30]));
    }

    #[test]
    fn reads_other_layouts() {
        let mut file = b"ply\nformat binary_little_endian 1.0\nelement vertex 2\n\
            property uchar red\nproperty float x\nproperty double weight\nproperty float y\n\
            property float z\nelement face 1\nproperty list uchar int vertex_indices\n\
            end_header\n"
            .to_vec();
        for x in [1.0f32, f32::NAN] {
            file.push(9);
            file.extend(x.to_le_bytes());
            file.extend(7.0f64.to_le_bytes());
            file.extend(2.0f32.to_le_bytes());
            file.extend(3.0f32.to_le_bytes());
        }
        let expected = CloudPoint {
            position: Point3::new(1.0, 2.0, 3.0),
            frame: 0,
            distance: 0.0,
            to_scanner: Vector3::zeros(),
        };
        assert_eq!(parse(&file).unwrap(), [expected], "one point is not finite");
    }

    #[test]
    fn explains_files_it_cannot_read() {
        assert!(matches!(parse(b"hello"), Err(PlyError::NotPly)));
        assert!(matches!(parse(b"ply\nformat"), Err(PlyError::Damaged(_))));
        let head = "ply\nformat binary_little_endian 1.0\n";
        let xyz = "property float x\nproperty float y\nproperty float z\n";
        let unsupported = [
            format!("ply\nformat ascii 1.0\nelement vertex 1\n{xyz}end_header\n"),
            format!("{head}element vertex 1\nproperty float x\nend_header\n"),
            format!("{head}element vertex 1\nproperty list uchar int a\n{xyz}end_header\n"),
            format!("{head}element vertex 1\nproperty odd a\n{xyz}end_header\n"),
            format!("{head}end_header\n"),
        ];
        for file in unsupported {
            assert!(
                matches!(parse(file.as_bytes()), Err(PlyError::Unsupported(_))),
                "{file}"
            );
        }
        for count in ["1", "99999999999999999", "-1"] {
            let file = format!("{head}element vertex {count}\n{xyz}end_header\n1234");
            assert!(
                matches!(parse(file.as_bytes()), Err(PlyError::Damaged(_))),
                "{file}"
            );
        }
    }
}
