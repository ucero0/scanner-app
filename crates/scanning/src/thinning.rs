//! Keeps clouds small. Many lines give over a million points per second, most
//! of them where there already are some.

use std::collections::HashSet;

use nalgebra::Point3;

/// Size of the small cubes that hold one point each, in millimetres.
const CUBE: f64 = 0.1;

#[derive(Default)]
pub(crate) struct Thinner {
    taken: HashSet<[i32; 3]>,
}

impl Thinner {
    /// Whether this is the first point in its cube.
    pub fn is_new(&mut self, point: &Point3<f64>) -> bool {
        let cube = point.coords.map(|value| (value / CUBE).floor() as i32);
        self.taken.insert(cube.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_cube_keeps_one_point() {
        let mut thinner = Thinner::default();
        let mut is_new = |x, y, z| thinner.is_new(&Point3::new(x, y, z));
        assert!(is_new(0.01, 0.01, 0.01));
        assert!(!is_new(0.09, 0.05, 0.02));
        assert!(is_new(-0.01, 0.01, 0.01), "zero is an edge like any other");
        assert!(is_new(0.01, 0.11, 0.01) && is_new(0.01, 0.01, 0.11));
    }
}
