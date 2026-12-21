use nalgebra::Point3;

/// The part of the points that must fit in the radius.
const MAIN_SHARE: f64 = 0.98;
/// Stray points beyond these shares of all heights are ignored.
const HEIGHT_SHARES: [f64; 2] = [0.01, 0.99];

/// Place and size of a cloud, without a few points far away.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Extent {
    pub center: Point3<f32>,
    pub radius: f32,
    /// Lowest and highest z.
    pub heights: [f32; 2],
}

impl Extent {
    pub fn new<'a>(points: impl Iterator<Item = &'a Point3<f32>> + Clone) -> Self {
        let axis = |axis| points.clone().map(|p| p[axis]).collect::<Vec<_>>();
        let mut heights = axis(2);
        let center = Point3::new(
            at_share(&mut axis(0), 0.5),
            at_share(&mut axis(1), 0.5),
            at_share(&mut heights, 0.5),
        );
        let distances = points.clone().map(|p| (p - center).norm());
        Self {
            center,
            radius: at_share(&mut distances.collect::<Vec<_>>(), MAIN_SHARE),
            heights: HEIGHT_SHARES.map(|share| at_share(&mut heights, share)),
        }
    }

    /// Grows to hold another part too. The heights stay the same.
    pub fn including(self, other: &Self) -> Self {
        let apart = other.center - self.center;
        let distance = apart.norm();
        if distance + other.radius <= self.radius {
            return self;
        }
        let (center, radius) = if distance + self.radius <= other.radius {
            (other.center, other.radius)
        } else {
            let radius = (self.radius + distance + other.radius) / 2.0;
            let step = apart * ((radius - self.radius) / distance);
            (self.center + step, radius)
        };
        Self {
            center,
            radius,
            ..self
        }
    }
}

/// The value that is larger than the given share of all values.
fn at_share(values: &mut [f32], share: f64) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let index = ((values.len() - 1) as f64 * share).round() as usize;
    *values.select_nth_unstable_by(index, f32::total_cmp).1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_few_stray_points_do_not_count() {
        let point = Point3::<f32>::new;
        let mut points: Vec<_> = (0..1000)
            .map(|i| point((i % 10) as f32, (i / 10 % 10) as f32, (i / 100) as f32))
            .collect();
        points.extend([point(5000.0, 0.0, 0.0), point(0.0, 0.0, -9000.0)]);
        let extent = Extent::new(points.iter());
        assert!((extent.center - Point3::new(4.5, 4.5, 4.5)).norm() < 1.0);
        assert!((5.0..9.0).contains(&extent.radius), "{extent:?}");
        assert_eq!(extent.heights, [0.0, 9.0]);
        assert_eq!(Extent::new([].iter()).radius, 0.0);
    }

    #[test]
    fn two_parts_fit_together() {
        let part = |x, radius| Extent {
            center: Point3::new(x, 0.0, 0.0),
            radius,
            heights: [x, x + 1.0],
        };
        let both = part(0.0, 1.0).including(&part(10.0, 3.0));
        assert_eq!((both.center.x, both.radius), (6.0, 7.0));
        assert_eq!(both.heights, [0.0, 1.0]);
        // One inside the other, either way round.
        for (a, b) in [
            (part(0.0, 9.0), part(2.0, 1.0)),
            (part(2.0, 1.0), part(0.0, 9.0)),
        ] {
            let both = a.including(&b);
            assert_eq!((both.center.x, both.radius), (0.0, 9.0));
        }
    }
}
