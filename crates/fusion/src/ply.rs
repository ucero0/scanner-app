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

/// What a PLY file holds.
#[derive(Debug, Clone, PartialEq)]
pub struct Cloud {
    pub points: Vec<CloudPoint>,
    /// One for each point, or `None` in a file without colours.
    pub colors: Option<Vec<[u8; 3]>>,
    /// The markers on the plate, in millimetres. Empty when unknown.
    pub markers: Vec<Point3<f32>>,
}

impl Cloud {
    /// What comes back from a file with these points.
    pub fn colored(points: &[ColoredPoint], markers: Vec<Point3<f32>>) -> Self {
        let point = |p: &ColoredPoint| CloudPoint {
            position: p.position,
            frame: 0,
            distance: 0.0,
            to_scanner: p.to_scanner,
        };
        Self {
            points: points.iter().map(point).collect(),
            colors: Some(points.iter().map(|p| p.color).collect()),
            markers,
        }
    }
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

const COLORS: [&str; 3] = ["red", "green", "blue"];
/// Marks a header comment with the place of a marker. Other programs skip it.
const MARKER: &str = "marker";

pub fn write_ply(
    path: &Path,
    points: &[CloudPoint],
    markers: &[Point3<f32>],
) -> Result<(), PlyError> {
    let mut file = BufWriter::new(File::create(path)?);
    write!(
        file,
        "ply\nformat binary_little_endian 1.0\ncomment millimetres\n{}element vertex {}\n\
         property float x\nproperty float y\nproperty float z\nproperty uint frame\n\
         property float distance\n{TO_SCANNER}end_header\n",
        marker_comments(markers),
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
pub fn write_colored_ply(
    path: &Path,
    points: &[ColoredPoint],
    markers: &[Point3<f32>],
) -> Result<(), PlyError> {
    let mut file = BufWriter::new(File::create(path)?);
    write!(
        file,
        "ply\nformat binary_little_endian 1.0\ncomment millimetres\n{}element vertex {}\n\
         property float x\nproperty float y\nproperty float z\nproperty uchar red\n\
         property uchar green\nproperty uchar blue\n{TO_SCANNER}end_header\n",
        marker_comments(markers),
        points.len()
    )?;
    for point in points {
        write_floats(&mut file, &point.position.coords)?;
        file.write_all(&point.color)?;
        write_floats(&mut file, &point.to_scanner)?;
    }
    Ok(file.flush()?)
}

/// With the colours, if it has some.
pub fn write_cloud(path: &Path, cloud: &Cloud) -> Result<(), PlyError> {
    let Some(colors) = &cloud.colors else {
        return write_ply(path, &cloud.points, &cloud.markers);
    };
    let point = |(p, &color): (&CloudPoint, &[u8; 3])| ColoredPoint {
        position: p.position,
        color,
        to_scanner: p.to_scanner,
    };
    let points: Vec<_> = cloud.points.iter().zip(colors).map(point).collect();
    write_colored_ply(path, &points, &cloud.markers)
}

fn marker_comments(markers: &[Point3<f32>]) -> String {
    let line = |m: &Point3<f32>| format!("comment {MARKER} {} {} {}\n", m.x, m.y, m.z);
    markers.iter().map(line).collect()
}

fn write_floats(file: &mut impl Write, values: &Vector3<f32>) -> io::Result<()> {
    values
        .iter()
        .try_for_each(|value| file.write_all(&value.to_le_bytes()))
}

/// Reads binary little-endian files, from this app or another. Points that are
/// not finite are left out.
pub fn read_ply(path: &Path) -> Result<Cloud, PlyError> {
    parse(&fs::read(path)?)
}

const HEADER_END: &[u8] = b"end_header\n";

fn parse(file: &[u8]) -> Result<Cloud, PlyError> {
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
    let mut points = Vec::with_capacity(layout.count);
    let mut colors = Vec::new();
    for bytes in body.chunks_exact(layout.stride) {
        let point = layout.read(bytes);
        if point.position.iter().all(|v| v.is_finite()) {
            points.push(point);
            colors.extend(layout.color.map(|at| at.map(|at| bytes[at])));
        }
    }
    Ok(Cloud {
        points,
        colors: layout.color.map(|_| colors),
        markers: layout.markers,
    })
}

/// Where the values we use are inside one point.
struct Layout {
    count: usize,
    stride: usize,
    position: [usize; 3],
    frame: Option<usize>,
    distance: Option<usize>,
    to_scanner: [Option<usize>; 3],
    color: Option<[usize; 3]>,
    markers: Vec<Point3<f32>>,
}

impl Layout {
    fn parse(header: &str) -> Result<Self, PlyError> {
        let mut count = None;
        let mut stride = 0;
        let mut position = [None; 3];
        let mut frame = None;
        let mut distance = None;
        let mut to_scanner = [None; 3];
        let mut color = [None; 3];
        let mut markers = Vec::new();
        for line in header.lines() {
            let words: Vec<_> = line.split_whitespace().collect();
            match words[..] {
                ["format", "binary_little_endian", _] => {}
                ["format", ..] => return Err(PlyError::Unsupported("it is not binary")),
                ["comment", MARKER, x, y, z] => {
                    let value = |text: &str| text.parse().ok().filter(|v: &f32| v.is_finite());
                    let marker = value(x).zip(value(y)).zip(value(z));
                    let ((x, y), z) = marker.ok_or(PlyError::Damaged("bad marker"))?;
                    markers.push(Point3::new(x, y, z));
                }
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
                    let channel = COLORS.iter().position(|c| *c == name);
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
                            let is_byte = matches!(kind, "uchar" | "uint8");
                            if let Some(channel) = channel.filter(|_| is_byte) {
                                color[channel] = Some(stride);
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
            color: match color {
                [Some(red), Some(green), Some(blue)] => Some([red, green, blue]),
                _ => None,
            },
            markers,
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
        let markers = [Point3::new(1.0, -20.125, 1e-7), Point3::new(0.1, 5.0, 3.0)];
        for (points, markers) in [(points(), markers.to_vec()), (vec![], vec![])] {
            write_ply(&path, &points, &markers).unwrap();
            let expected = Cloud {
                points,
                colors: None,
                markers,
            };
            assert_eq!(read_ply(&path).unwrap(), expected);
        }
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
        write_colored_ply(&path, &[point(1), point(2)], &[Point3::new(7.0, 8.0, 9.0)]).unwrap();
        let read = read_ply(&path).unwrap();
        assert_eq!(
            [read.points[0].position.x, read.points[1].position.x],
            [1.0, 2.0]
        );
        assert_eq!(read.points[1].to_scanner, Vector3::x());
        assert_eq!(read.colors, Some(vec![[1, 20, 30], [2, 20, 30]]));
        assert_eq!(read.markers, [Point3::new(7.0, 8.0, 9.0)]);
        let same = Cloud::colored(&[point(1), point(2)], read.markers.clone());
        assert_eq!(read, same);
        let copy = folder.path().join("copy.ply");
        write_cloud(&copy, &same).unwrap();
        assert_eq!(fs::read(&copy).unwrap(), fs::read(&path).unwrap());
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
        let cloud = parse(&file).unwrap();
        assert_eq!(cloud.points, [expected], "one point is not finite");
        assert_eq!(cloud.colors, None, "only red");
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
        let file = format!("{head}comment marker 1 two 3\nelement vertex 0\n{xyz}end_header\n");
        assert!(matches!(
            parse(file.as_bytes()),
            Err(PlyError::Damaged("bad marker"))
        ));
        for count in ["1", "99999999999999999", "-1"] {
            let file = format!("{head}element vertex {count}\n{xyz}end_header\n1234");
            assert!(
                matches!(parse(file.as_bytes()), Err(PlyError::Damaged(_))),
                "{file}"
            );
        }
    }
}
