//! How a point cloud looks, with the choices of SolidCraft's Edit Point Cloud
//! card (story U-10). Nothing here changes the points themselves.

use rayon::prelude::*;

use crate::cloud_view::Dot;

/// Pixels.
pub const DOT_SIZES: std::ops::RangeInclusive<f32> = 0.5..=16.0;
const DOT_SIZE: f32 = 2.0;
/// The lowest and highest share of the points that an automatic range leaves
/// out, so that a few stray points don't use up the colours.
const TAIL: f64 = 0.02;
/// From low to high. `ramp_color` in points.wgsl is the same.
const RAMP: [[f32; 3]; 5] = [
    [40.0, 70.0, 200.0],
    [30.0, 170.0, 230.0],
    [60.0, 200.0, 90.0],
    [240.0, 220.0, 60.0],
    [230.0, 70.0, 50.0],
];
const BINS: usize = 512;
/// For the parts of a cloud that are counted at the same time.
const CHUNK: usize = 1 << 16;
/// A cloud must grow by this much before it is counted again.
const GROWTH: f64 = 1.1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    pub const ALL: [Self; 3] = [Self::X, Self::Y, Self::Z];

    pub fn name(self) -> &'static str {
        match self {
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Height",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Coloring {
    /// The colours of the points themselves.
    File,
    Single,
    Along(Axis),
}

impl Coloring {
    pub const ALL: [Self; 5] = [
        Self::File,
        Self::Single,
        Self::Along(Axis::Z),
        Self::Along(Axis::X),
        Self::Along(Axis::Y),
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::File => "File Colors",
            Self::Single => "Single Color",
            Self::Along(axis) => axis.name(),
        }
    }
}

/// Only points in the range are drawn, in millimetres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Filter {
    pub axis: Axis,
    pub range: [f32; 2],
}

#[derive(Debug, Clone, PartialEq)]
pub struct CloudLook {
    pub dot_pixels: f32,
    pub coloring: Coloring,
    /// Red, green and blue.
    pub single: [u8; 3],
    /// `None` follows the points.
    pub range: Option<[f32; 2]>,
    /// At most one for each axis.
    pub filters: Vec<Filter>,
    /// Darker where the surface turns away. SolidCraft draws points without it.
    pub is_shaded: bool,
}

/// Where the colour of a cloud's points comes from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Paint {
    Own,
    Same([u8; 3]),
    /// The ramp between two positions on an axis.
    Along(Axis, [f32; 2]),
}

/// What the graphics card needs to know about a cloud's look.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    pub paint: Paint,
    pub dot_pixels: f32,
    pub is_shaded: bool,
    /// The kept range of each axis.
    pub kept: [[f32; 2]; 3],
}

impl Style {
    pub fn keeps(&self, position: &[f32; 3]) -> bool {
        let mut parts = position.iter().zip(&self.kept);
        parts.all(|(p, [low, high])| (low..=high).contains(&p))
    }
}

impl CloudLook {
    pub fn new(coloring: Coloring) -> Self {
        Self {
            dot_pixels: DOT_SIZE,
            coloring,
            single: [200; 3],
            range: None,
            filters: Vec::new(),
            is_shaded: true,
        }
    }

    pub fn single(color: [u8; 3]) -> Self {
        Self {
            single: color,
            ..Self::new(Coloring::Single)
        }
    }

    /// Shows every point again, in the automatic range. For points that moved.
    pub fn forget_places(&mut self) {
        self.range = None;
        self.filters.clear();
    }

    pub fn style(&self, spread: &Spread) -> Style {
        let paint = match self.coloring {
            Coloring::File => Paint::Own,
            Coloring::Single => Paint::Same(self.single),
            Coloring::Along(axis) => Paint::Along(axis, self.shown_range(axis, spread)),
        };
        Style {
            paint,
            dot_pixels: self.dot_pixels,
            is_shaded: self.is_shaded,
            kept: Axis::ALL.map(|axis| self.kept(axis)),
        }
    }

    /// Everything without a filter.
    fn kept(&self, axis: Axis) -> [f32; 2] {
        let filter = self.filters.iter().find(|f| f.axis == axis);
        filter.map_or([f32::MIN, f32::MAX], |f| f.range)
    }

    /// The positions with the first and last colour.
    pub fn shown_range(&self, axis: Axis, spread: &Spread) -> [f32; 2] {
        self.range
            .unwrap_or_else(|| spread.on(axis).most(self.kept(axis)))
    }
}

/// How the points lie along one axis.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Histogram {
    /// The first and last position, in millimetres.
    pub ends: [f32; 2],
    /// Points in equal parts between the ends.
    pub counts: Vec<u32>,
}

impl Histogram {
    fn width(&self) -> f32 {
        (self.ends[1] - self.ends[0]) / self.counts.len().max(1) as f32
    }

    /// The range of the points inside `kept`, without the outermost ones.
    fn most(&self, kept: [f32; 2]) -> [f32; 2] {
        let start = |i: usize| self.ends[0] + self.width() * i as f32;
        let is_kept = |i: usize| start(i + 1) >= kept[0] && start(i) <= kept[1];
        let bins = self.counts.iter().enumerate().filter(|(i, _)| is_kept(*i));
        let bins: Vec<_> = bins.map(|(i, count)| (i, u64::from(*count))).collect();
        let total: u64 = bins.iter().map(|(_, count)| count).sum();
        let tail = (total as f64 * TAIL) as u64;
        let is_past_tail = |passed: &mut u64, count: u64| {
            *passed += count;
            *passed > tail
        };
        let (mut below, mut above) = (0, 0);
        let mut upwards = bins.iter();
        let low = upwards.find(|(_, count)| is_past_tail(&mut below, *count));
        let mut downwards = bins.iter().rev();
        let high = downwards.find(|(_, count)| is_past_tail(&mut above, *count));
        match (low, high) {
            (Some((low, _)), Some((high, _))) => {
                [start(*low).max(kept[0]), start(high + 1).min(kept[1])]
            }
            _ => self.ends,
        }
    }
}

/// How the points of a cloud lie along each axis.
#[derive(Debug, Clone, Default)]
pub struct Spread {
    axes: [Histogram; 3],
    count: usize,
}

impl Spread {
    pub fn of(dots: &[Dot]) -> Self {
        let none = [[f32::INFINITY, f32::NEG_INFINITY]; 3];
        let join = |a: [[f32; 2]; 3], b: [[f32; 2]; 3]| {
            std::array::from_fn(|i| [a[i][0].min(b[i][0]), a[i][1].max(b[i][1])])
        };
        let ends = dots.par_iter().map(|dot| dot.position.map(|p| [p, p]));
        let ends = ends.reduce(|| none, join);
        if dots.is_empty() {
            return Self::default();
        }
        let scale = ends.map(|[low, high]| BINS as f32 / (high - low).max(f32::MIN_POSITIVE));
        let empty = || vec![[0_u32; 3]; BINS];
        let counts = dots.par_chunks(CHUNK).map(|dots| {
            let mut counts = empty();
            for dot in dots {
                for (axis, position) in dot.position.iter().enumerate() {
                    let bin = (position - ends[axis][0]) * scale[axis];
                    counts[(bin as usize).min(BINS - 1)][axis] += 1;
                }
            }
            counts
        });
        let counts = counts.reduce(empty, |mut a, b| {
            for (a, b) in a.iter_mut().flatten().zip(b.iter().flatten()) {
                *a += b;
            }
            a
        });
        Self {
            axes: std::array::from_fn(|axis| Histogram {
                ends: ends[axis],
                counts: counts.iter().map(|bin| bin[axis]).collect(),
            }),
            count: dots.len(),
        }
    }

    /// Counting a growing cloud for every picture would be slow.
    pub fn is_outdated(&self, count: usize) -> bool {
        count as f64 > self.count as f64 * GROWTH || count < self.count
    }

    pub fn on(&self, axis: Axis) -> &Histogram {
        &self.axes[axis as usize]
    }
}

/// The colour of the ramp, for `place` from 0 to 1.
pub fn ramp_color(place: f32) -> [u8; 3] {
    let part = place.clamp(0.0, 1.0) * (RAMP.len() - 1) as f32;
    let first = (part as usize).min(RAMP.len() - 2);
    let share = part - first as f32;
    std::array::from_fn(|i| {
        (RAMP[first][i] * (1.0 - share) + RAMP[first + 1][i] * share).round() as u8
    })
}

#[cfg(test)]
mod tests {
    use nalgebra::Vector3;

    use super::*;

    fn dots(heights: impl Iterator<Item = f32>) -> Vec<Dot> {
        let dot = |z: f32| Dot::new([1.0, -z, z], [9; 3], Vector3::zeros());
        heights.map(dot).collect()
    }

    fn close(a: [f32; 2], b: [f32; 2], error: f32) -> bool {
        (a[0] - b[0]).abs() <= error && (a[1] - b[1]).abs() <= error
    }

    #[test]
    fn stray_points_do_not_use_up_the_colors() {
        let even = (0..100_000).map(|i| i as f32 / 1000.0);
        let spread = Spread::of(&dots(even.chain([500.0])));
        let look = CloudLook::new(Coloring::Along(Axis::Z));
        let range = look.shown_range(Axis::Z, &spread);
        assert!(close(range, [2.0, 98.0], 1.0), "{range:?}");
        assert_eq!(spread.on(Axis::Z).ends, [0.0, 500.0]);
        let total: u32 = spread.on(Axis::Y).counts.iter().sum();
        assert_eq!(total, 100_001);
    }

    #[test]
    fn the_automatic_range_follows_a_filter_and_a_chosen_one_stays() {
        let spread = Spread::of(&dots((0..100_000).map(|i| i as f32 / 1000.0)));
        let mut look = CloudLook::new(Coloring::Along(Axis::Z));
        let range = [40.0, 60.0];
        look.filters = vec![Filter {
            axis: Axis::Z,
            range,
        }];
        let shown = look.shown_range(Axis::Z, &spread);
        assert!(close(shown, [40.4, 59.6], 0.4), "{shown:?}");
        look.range = Some([1.0, 2.0]);
        let style = look.style(&spread);
        assert_eq!(style.paint, Paint::Along(Axis::Z, [1.0, 2.0]));
        assert!(style.keeps(&[1e9, -1e9, 60.0]));
        assert!(!style.keeps(&[0.0, 0.0, 60.1]));
    }

    #[test]
    fn turned_points_keep_their_colors_but_no_old_ranges() {
        let mut look = CloudLook {
            dot_pixels: 5.0,
            range: Some([1.0, 2.0]),
            filters: vec![Filter {
                axis: Axis::Z,
                range: [1.0, 2.0],
            }],
            ..CloudLook::single([1, 2, 3])
        };
        look.forget_places();
        let expected = CloudLook {
            dot_pixels: 5.0,
            ..CloudLook::single([1, 2, 3])
        };
        assert_eq!(look, expected);
    }

    #[test]
    fn empty_and_flat_clouds_have_a_range() {
        let look = CloudLook::new(Coloring::Along(Axis::X));
        for heights in [vec![], vec![5.0], vec![1.0, 2.0]] {
            let spread = Spread::of(&dots(heights.into_iter()));
            let [low, high] = look.shown_range(Axis::X, &spread);
            assert!(low.is_finite() && high.is_finite());
        }
    }

    #[test]
    fn a_growing_cloud_is_counted_again_only_now_and_then() {
        let spread = Spread::of(&dots((0..1000).map(|i| i as f32)));
        assert!(!spread.is_outdated(1000) && !spread.is_outdated(1050));
        assert!(spread.is_outdated(1200) && spread.is_outdated(10));
        assert!(Spread::default().is_outdated(1));
    }

    #[test]
    fn the_ramp_goes_from_blue_to_red() {
        assert_eq!(ramp_color(-1.0), [40, 70, 200]);
        assert_eq!(ramp_color(0.5), [60, 200, 90]);
        assert_eq!(ramp_color(2.0), [230, 70, 50]);
    }
}
