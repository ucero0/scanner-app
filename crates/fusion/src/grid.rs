//! Finds everything near a place quickly, by sorting it into cubes.

use std::ops::Range;

use nalgebra::Vector3;
use rayon::prelude::*;

/// Bits for each axis of a cube's number.
const BITS: u32 = 21;
const HALF: i64 = 1 << (BITS - 1);

/// Belongs to a list that [`Grid::sort`] has put in order.
pub(crate) struct Grid {
    size: f32,
    keys: Vec<u64>,
}

impl Grid {
    /// Sorts the items by their cube. Whatever is within `size` of a place is in
    /// its cube or one of the 26 around it.
    pub fn sort<T: Send + Sync>(
        items: &mut Vec<T>,
        size: f32,
        position: impl Fn(&T) -> Vector3<f32> + Sync,
    ) -> Self {
        let keyed = std::mem::take(items).into_par_iter();
        let keyed = keyed.map(|item| (key(&position(&item), size), item));
        let mut keyed: Vec<_> = keyed.collect();
        // Keeps the order inside a cube, so that the result is always the same.
        keyed.par_sort_by_key(|(key, _)| *key);
        let (keys, sorted) = keyed.into_par_iter().unzip();
        *items = sorted;
        Self { size, keys }
    }

    /// The items of every cube that has some.
    pub fn cubes(&self) -> Vec<Range<usize>> {
        let mut start = 0;
        let cubes = self.keys.chunk_by(|a, b| a == b).map(|cube| {
            start += cube.len();
            start - cube.len()..start
        });
        cubes.collect()
    }

    /// Where the items near this place are, among others.
    pub fn near(&self, place: &Vector3<f32>) -> [Range<usize>; 9] {
        let [x, y, z] = cube(place, self.size);
        std::array::from_fn(|i| {
            let (y, z) = (y + i as i64 % 3 - 1, z + i as i64 / 3 - 1);
            // Neighbours along x follow each other.
            let (first, last) = (pack([x - 1, y, z]), pack([x + 1, y, z]));
            let start = self.keys.partition_point(|key| *key < first);
            let count = self.keys[start..]
                .iter()
                .take_while(|k| **k <= last)
                .count();
            start..start + count
        })
    }

    /// Calculates something for each item from all items near it.
    pub fn map<T: Sync, R: Send>(
        &self,
        items: &[T],
        position: impl Fn(&T) -> Vector3<f32> + Sync,
        calculate: impl Fn(&T, &[&[T]; 9]) -> R + Sync,
    ) -> Vec<R> {
        let cubes = self.cubes();
        let results = cubes.par_iter().with_min_len(64).flat_map_iter(|cube| {
            let near = self.near(&position(&items[cube.start]));
            let near = near.map(|range| &items[range]);
            let calculate = &calculate;
            items[cube.clone()]
                .iter()
                .map(move |item| calculate(item, &near))
        });
        results.collect()
    }
}

fn cube(place: &Vector3<f32>, size: f32) -> [i64; 3] {
    place.map(|v| (v / size).floor() as i64).into()
}

fn key(place: &Vector3<f32>, size: f32) -> u64 {
    pack(cube(place, size))
}

/// Cubes further away than any scanner sees share the outermost numbers.
fn pack(cube: [i64; 3]) -> u64 {
    let [x, y, z] = cube.map(|v| (v + HALF).clamp(0, 2 * HALF - 1) as u64);
    z << (2 * BITS) | y << BITS | x
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_same_neighbours_as_comparing_all() {
        let place = |i: u32| {
            let value = |step: u32| (i * step % 997) as f32 / 100.0 - 5.0;
            Vector3::new(value(31), value(173), value(607))
        };
        let mut items: Vec<_> = (0..900).map(place).collect();
        let grid = Grid::sort(&mut items, 1.0, |item| *item);
        let count = |item: &Vector3<f32>, others: &mut dyn Iterator<Item = &Vector3<f32>>| {
            others.filter(|other| (*other - item).norm() < 1.0).count()
        };
        let found = grid.map(
            &items,
            |item| *item,
            |item, near| count(item, &mut near.iter().copied().flatten()),
        );
        let expected: Vec<_> = items.iter().map(|i| count(i, &mut items.iter())).collect();
        assert_eq!(found, expected);
        assert!(expected.iter().any(|n| *n > 3));
    }
}
