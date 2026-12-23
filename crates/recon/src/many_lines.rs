//! Matches patterns with many laser lines (stories X-02 to X-04).
//!
//! Each row shows many lines in both images. The calibration tells where every
//! line would be in the right image, so a wrong line can fit by chance on a few
//! rows, but not along a whole piece of line. Pieces are therefore named as a
//! whole.

use calibration::{LaserLine, Rectifier};
use nalgebra::Point2;

use crate::profile::{Profile, rectify};
use crate::{ProfileSettings, Stroke};

/// Largest distance to the calculated place in the right image, in pixels.
/// On 57 images of flat boards, this value matched the most points.
const TOLERANCE: f64 = 0.7;
/// Rows that must fit before a piece gets a name.
const MIN_ROWS: usize = 10;
/// How many times more rows the best line must fit than the second best.
const MIN_LEAD: usize = 2;
/// At least one in this many rows of a piece must fit its line. On a turntable
/// scan, 4 removed most points of the background, and 2 also lost real ones.
const FITTING_ROWS: usize = 4;

/// Where a piece of line crosses an image row.
struct Crossing {
    x: f64,
    piece: usize,
}

/// All crossings of the rectified rows, from left to right. Both images use the
/// same whole rows.
struct Rows {
    rows: Vec<Vec<Crossing>>,
    /// How many rows each piece crosses.
    lengths: Vec<usize>,
}

impl Rows {
    fn new(strokes: &[Stroke], map: impl Fn(Point2<f64>) -> Point2<f64>) -> Self {
        let mut rows: Vec<Vec<Crossing>> = Vec::new();
        let mut lengths = vec![0; strokes.len()];
        for (piece, stroke) in strokes.iter().enumerate() {
            let points = rectify(stroke, &map);
            for pair in points.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                // The end belongs to the next pair.
                let mut y = a.y.max(0.0).ceil();
                while y < b.y {
                    let x = a.x + (y - a.y) / (b.y - a.y) * (b.x - a.x);
                    let row = y as usize;
                    if rows.len() <= row {
                        rows.resize_with(row + 1, Vec::new);
                    }
                    rows[row].push(Crossing { x, piece });
                    lengths[piece] += 1;
                    y += 1.0;
                }
            }
        }
        for row in &mut rows {
            row.sort_by(|a, b| a.x.total_cmp(&b.x));
        }
        Self { rows, lengths }
    }

    /// The crossing within `TOLERANCE` of `x` that is nearest to it. `starts`
    /// are those of the row.
    fn nearest<'a>(row: &'a [Crossing], starts: &[u16], x: f64) -> Option<&'a Crossing> {
        // Everything before this place is too far to the left.
        let first = usize::from(*starts.get((x - TOLERANCE).max(0.0) as usize)?);
        let near = row[first..].iter().take_while(|c| c.x <= x + TOLERANCE);
        near.filter(|c| (c.x - x).abs() <= TOLERANCE)
            .min_by(|a, b| (a.x - x).abs().total_cmp(&(b.x - x).abs()))
    }

    /// For each whole x, the number of crossings to the left of it. With this,
    /// [`Self::nearest`] doesn't have to search.
    fn starts(row: &[Crossing], starts: &mut Vec<u16>) {
        starts.clear();
        for (index, crossing) in (0..).zip(row) {
            // Up to and including the crossing's own pixel.
            let end = crossing.x.max(0.0) as usize + 1;
            if starts.len() < end {
                starts.resize(end, index);
            }
        }
    }
}

/// A left and a right point that fit the same line.
struct Pair {
    left: Point2<f64>,
    left_piece: usize,
    right_x: f64,
    right_piece: usize,
    line: usize,
    /// Whether the place is at an accepted distance.
    is_in_range: bool,
}

/// `lines` are the lines that this image can show.
pub fn build_many_lines(
    left: &[Stroke],
    right: &[Stroke],
    rectifier: &Rectifier,
    lines: &[LaserLine],
    settings: &ProfileSettings,
) -> Profile {
    let left = Rows::new(left, |p| rectifier.left(p));
    let right = Rows::new(right, |p| rectifier.right(p));
    let pairs = possible_pairs(&left, &right, rectifier, lines, settings);
    let left_names = name_pieces(&left.lengths, lines.len(), &pairs, |p| p.left_piece);
    let right_names = name_pieces(&right.lengths, lines.len(), &pairs, |p| p.right_piece);

    let is_named = |p: &&Pair| {
        p.is_in_range
            && left_names[p.left_piece] == Some(p.line)
            && right_names[p.right_piece] == Some(p.line)
    };
    let named = pairs.iter().filter(is_named);
    let points: Vec<_> = named
        .filter_map(|p| rectifier.triangulate(p.left, p.right_x))
        .collect();
    let crossings: usize = left.rows.iter().map(Vec::len).sum();
    Profile {
        unmatched: crossings.saturating_sub(points.len()),
        points,
        ambiguous: 0,
    }
}

/// Pairs at any distance. Otherwise lines on a far background would get the name
/// of a nearer line that fits by chance.
fn possible_pairs(
    left: &Rows,
    right: &Rows,
    rectifier: &Rectifier,
    lines: &[LaserLine],
    settings: &ProfileSettings,
) -> Vec<Pair> {
    let mut pairs = Vec::new();
    let mut starts = Vec::new();
    for (row, (crossings, others)) in left.rows.iter().zip(&right.rows).enumerate() {
        Rows::starts(others, &mut starts);
        for crossing in crossings {
            let place = Point2::new(crossing.x, row as f64);
            for (line, curve) in lines.iter().enumerate() {
                let expected = curve.right_x(place);
                let Some(other) = Rows::nearest(others, &starts, expected) else {
                    continue;
                };
                let is_in_range = rectifier
                    .depth(place.x, expected)
                    .is_some_and(|depth| (settings.near..=settings.far).contains(&depth));
                pairs.push(Pair {
                    left: place,
                    left_piece: crossing.piece,
                    right_x: other.x,
                    right_piece: other.piece,
                    line,
                    is_in_range,
                });
            }
        }
    }
    pairs
}

/// The laser line that each piece belongs to, if one is clearly the best.
fn name_pieces(
    lengths: &[usize],
    lines: usize,
    pairs: &[Pair],
    piece: impl Fn(&Pair) -> usize,
) -> Vec<Option<usize>> {
    let mut fits = vec![vec![0; lines]; lengths.len()];
    for pair in pairs {
        fits[piece(pair)][pair.line] += 1;
    }
    let best = |(fits, length): (Vec<usize>, &usize)| {
        let (name, most) = (0..).zip(&fits).max_by_key(|(_, fit)| **fit)?;
        let others = (0..).zip(&fits).filter(|(line, _)| *line != name);
        let second = others.map(|(_, fit)| *fit).max().unwrap_or(0);
        let is_clear = *most >= MIN_ROWS && *most >= MIN_LEAD * second;
        (is_clear && FITTING_ROWS * most >= *length).then_some(name)
    };
    fits.into_iter().zip(lengths).map(best).collect()
}

#[cfg(test)]
mod tests {
    use calibration::StereoCalibration;
    use nalgebra::Point3;

    use super::*;
    use crate::StrokePoint;

    fn rectifier() -> Rectifier {
        let text = include_str!("../../calibration/testdata/example-camparam.yaml");
        Rectifier::new(&StereoCalibration::from_yaml(text).unwrap()).unwrap()
    }

    /// Upright pieces of line at these places.
    fn pieces(places: &[f64]) -> Vec<Stroke> {
        let piece = |&x: &f64| {
            let point = |row| StrokePoint {
                x,
                row,
                saturated: false,
            };
            (500..600).map(point).collect()
        };
        places.iter().map(piece).collect()
    }

    const LEFT: [f64; 3] = [700.0, 800.0, 900.0];
    const RIGHT: [f64; 3] = [600.0, 640.0, 770.0];

    /// Line n passes through LEFT[n] and RIGHT[n]. The others are far away.
    fn lines(rectifier: &Rectifier) -> Vec<LaserLine> {
        let line = |(left, right): (&f64, &f64)| {
            let left = rectifier.left(Point2::new(*left, 550.0));
            let right = rectifier.right(Point2::new(*right, 550.0));
            LaserLine::straight(-1.0, left.x + right.x)
        };
        LEFT.iter().zip(&RIGHT).map(line).collect()
    }

    fn settings() -> ProfileSettings {
        ProfileSettings {
            near: 1.0,
            far: 1e6,
            sheet: None,
        }
    }

    fn near(points: &[Point3<f64>], x: f64) -> usize {
        points.iter().filter(|p| (p.x - x).abs() < 1.0).count()
    }

    #[test]
    fn every_piece_finds_its_partner_among_many() {
        let rectifier = rectifier();
        let lines = lines(&rectifier);
        let (left, right) = (pieces(&LEFT), pieces(&RIGHT));
        let all = build_many_lines(&left, &right, &rectifier, &lines, &settings());
        for (l, r) in left.iter().zip(&right) {
            let (l, r) = (std::slice::from_ref(l), std::slice::from_ref(r));
            let alone = build_many_lines(l, r, &rectifier, &lines, &settings()).points;
            assert!(alone.len() > 20, "{}", alone.len());
            assert!(alone.iter().all(|p| all.points.contains(p)));
            assert!(near(&all.points, alone[0].x) >= alone.len());
        }
    }

    #[test]
    fn pieces_that_fit_no_line_or_two_lines_give_nothing() {
        let rectifier = rectifier();
        let mut lines = lines(&rectifier);
        let run = |left: &[f64], right: &[f64], lines: &[LaserLine]| {
            let (left, right) = (pieces(left), pieces(right));
            build_many_lines(&left, &right, &rectifier, lines, &settings())
        };
        // The left piece of line 0 with the right piece of line 1.
        let wrong = run(&LEFT[..1], &RIGHT[1..2], &lines);
        assert!(wrong.points.is_empty() && wrong.unmatched > 90, "{wrong:?}");
        assert!(run(&LEFT, &RIGHT, &[]).points.is_empty());
        lines.push(lines[0].clone());
        assert!(run(&LEFT[..1], &RIGHT[..1], &lines).points.is_empty());
    }

    #[test]
    fn the_nearest_crossing_is_found_only_within_the_tolerance() {
        let places = [3.2, 10.0, 10.9, 11.0, 50.5];
        let row = places.map(|x| Crossing { x, piece: 0 });
        let mut starts = Vec::new();
        Rows::starts(&row, &mut starts);
        for step in -20..700 {
            let x = f64::from(step) * 0.1 + 0.03;
            let near = places.into_iter().filter(|p| (p - x).abs() <= TOLERANCE);
            let expected = near.min_by(|a, b| (a - x).abs().total_cmp(&(b - x).abs()));
            let found = Rows::nearest(&row, &starts, x).map(|c| c.x);
            assert_eq!(found, expected, "{x}");
        }
        Rows::starts(&[], &mut starts);
        assert!(Rows::nearest(&[], &starts, 5.0).is_none());
    }

    #[test]
    fn a_long_piece_needs_more_than_a_few_fitting_rows() {
        let rectifier = rectifier();
        let lines = lines(&rectifier);
        let right = pieces(&RIGHT[..1]);
        // Only the first rows of the long piece have a partner.
        let run = |rows: usize| {
            let point = |row| StrokePoint {
                x: LEFT[0],
                row,
                saturated: false,
            };
            let left = [(500..500 + rows).map(point).collect()];
            build_many_lines(&left, &right, &rectifier, &lines, &settings()).points
        };
        assert!(run(100).len() > MIN_ROWS);
        assert!(run(600).is_empty());
    }

    #[test]
    fn a_far_line_never_gets_the_name_of_a_nearer_one() {
        let rectifier = rectifier();
        let mut lines = lines(&rectifier);
        lines.truncate(1);
        let (left, right) = (pieces(&LEFT[..1]), pieces(&RIGHT[..1]));
        let run = |right: &[Stroke], lines: &[LaserLine], settings: &ProfileSettings| {
            build_many_lines(&left, right, &rectifier, lines, settings).points
        };
        let far = run(&right, &lines, &settings())[0].z;
        // Another line fits a nearer place, where something else is by chance.
        let near_place = pieces(&[RIGHT[0] - 200.0]);
        let shift = |x| rectifier.right(Point2::new(x, 550.0)).x;
        let left_x = rectifier.left(Point2::new(LEFT[0], 550.0)).x;
        lines.push(LaserLine::straight(-1.0, left_x + shift(RIGHT[0] - 200.0)));
        let both: Vec<_> = right.iter().chain(&near_place).cloned().collect();
        let only_near = ProfileSettings {
            far: far * 0.95,
            ..settings()
        };
        assert!(!run(&near_place, &lines, &only_near).is_empty());
        assert!(run(&both, &lines, &only_near).is_empty());
    }
}
