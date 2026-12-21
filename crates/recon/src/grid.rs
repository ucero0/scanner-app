//! Measures the spacing of dots printed in a regular grid.

use std::collections::{BTreeMap, VecDeque};

use nalgebra::{Point3, Vector3};

/// How far a dot may be from its expected place, as a share of the spacing.
const TOLERANCE: f64 = 0.2;

type Cell = (i32, i32);

/// Diagonal steps get past rows of missing dots.
const STEPS: [Cell; 8] = [
    (1, 0),
    (-1, 0),
    (0, 1),
    (0, -1),
    (1, 1),
    (1, -1),
    (-1, 1),
    (-1, -1),
];

/// A flat grid that fits the dots best. Lengths are in millimetres.
#[derive(Debug, Clone, PartialEq)]
pub struct GridFit {
    pub origin: Point3<f64>,
    /// From one dot to the next, most nearly along the image rows.
    pub along_rows: Vector3<f64>,
    pub along_columns: Vector3<f64>,
    /// Distance of each dot used from its place in the grid.
    pub errors: Vec<f64>,
}

impl GridFit {
    /// `None` when the dots do not form a grid.
    pub fn new(dots: &[Point3<f64>]) -> Option<Self> {
        let cells = assign_cells(dots)?;
        let count = |pick: fn(&Cell) -> i32| {
            let mut values: Vec<_> = cells.values().map(pick).collect();
            values.sort_unstable();
            values.dedup();
            values.len()
        };
        if count(|c| c.0) < 2 || count(|c| c.1) < 2 {
            return None;
        }

        // Least squares for: dot = origin + column * a + row * b.
        let mut normal = nalgebra::Matrix3::zeros();
        let mut right = nalgebra::Matrix3::zeros();
        for (&i, &(column, row)) in &cells {
            let place = Vector3::new(1.0, column.into(), row.into());
            normal += place * place.transpose();
            right += place * dots[i].coords.transpose();
        }
        let solution = normal.try_inverse()? * right;
        let part = |i: usize| solution.row(i).transpose();
        let (origin, a, b) = (Point3::from(part(0)), part(1), part(2));
        let errors = cells
            .iter()
            .map(|(&i, &(column, row))| {
                (dots[i] - (origin + a * f64::from(column) + b * f64::from(row))).norm()
            })
            .collect();
        let (along_rows, along_columns) = if a.x.abs() >= b.x.abs() {
            (a, b)
        } else {
            (b, a)
        };
        Some(Self {
            origin,
            along_rows,
            along_columns,
            errors,
        })
    }
}

/// Walks from dot to dot and gives each a column and row number.
fn assign_cells(dots: &[Point3<f64>]) -> Option<BTreeMap<usize, Cell>> {
    let center = dots.iter().map(|d| d.coords).sum::<Vector3<f64>>() / dots.len().max(1) as f64;
    let nearest = |to: Point3<f64>, skip: Option<usize>| {
        (0..dots.len())
            .filter(|&i| Some(i) != skip)
            .map(|i| (i, (dots[i] - to).norm()))
            .min_by(|a, b| a.1.total_cmp(&b.1))
    };
    let (start, _) = nearest(center.into(), None)?;
    let (neighbour, spacing) = nearest(dots[start], Some(start))?;
    let a = dots[neighbour] - dots[start];
    let b = dots
        .iter()
        .map(|d| d - dots[start])
        .filter(|v| (v.norm() / spacing - 1.0).abs() < TOLERANCE)
        .find(|v| v.dot(&a).abs() < TOLERANCE * spacing * spacing)?;

    let mut cells = BTreeMap::from([(start, (0, 0))]);
    let mut queue = VecDeque::from([start]);
    while let Some(i) = queue.pop_front() {
        let (column, row) = cells[&i];
        for (dc, dr) in STEPS {
            let expected = dots[i] + a * f64::from(dc) + b * f64::from(dr);
            if let Some((next, distance)) = nearest(expected, None)
                && distance < TOLERANCE * spacing
                && !cells.contains_key(&next)
            {
                cells.insert(next, (column + dc, row + dr));
                queue.push_back(next);
            }
        }
    }
    Some(cells)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_a_tilted_grid_with_missing_dots() {
        let a = Vector3::new(9.8, 0.0, 1.989_974_9);
        let b = Vector3::new(0.0, 10.0, 0.0);
        let dots: Vec<_> = (0..80)
            .filter(|i| i % 11 != 3)
            .map(|i| {
                Point3::new(-40.0, -30.0, 300.0) + a * f64::from(i % 10) + b * f64::from(i / 10)
            })
            .collect();
        let grid = GridFit::new(&dots).unwrap();
        assert_eq!(grid.errors.len(), dots.len());
        assert!(grid.errors.iter().all(|e| *e < 1e-9));
        assert!((grid.along_rows.norm() - 10.0).abs() < 1e-6);
        assert!((grid.along_columns.norm() - 10.0).abs() < 1e-6);
        assert!(grid.along_rows.x.abs() > 9.0);
    }

    #[test]
    fn too_few_dots_are_not_a_grid() {
        let line: Vec<_> = (0..5)
            .map(|i| Point3::new(f64::from(i), 0.0, 300.0))
            .collect();
        assert_eq!(GridFit::new(&line), None);
        assert_eq!(GridFit::new(&[]), None);
    }
}
