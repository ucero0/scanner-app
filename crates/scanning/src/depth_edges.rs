//! Removes unreliable depth at the edges of objects (story H-03).
//!
//! The scanner smooths its depth image, so at an edge it draws a thin false
//! surface from the front to whatever is behind.

/// Surfaces tilted further away from the camera than this, in degrees, are left
/// out. Another view sees them better.
const STEEPEST: f64 = 75.0;
/// Pixels this close to an edge or a gap are left out too. Their depth is less
/// exact, and their colour can come from the background.
const MARGIN: usize = 3;

/// `depth` holds millimetres, row by row, with 0 where it is unknown. `focal` is
/// the focal length in pixels.
pub(crate) fn remove_steep_parts(depth: &[f64], width: usize, focal: f64) -> Vec<Option<f64>> {
    let limit = STEEPEST.to_radians().tan() / focal;
    let mut keep: Vec<_> = depth.iter().map(|&d| d > 0.0).collect();
    let mut compare = |a: usize, b: usize| {
        let (near, far) = (depth[a].min(depth[b]), depth[a].max(depth[b]));
        if near > 0.0 && far - near > limit * near {
            keep[a] = false;
            keep[b] = false;
        }
    };
    for i in 0..depth.len() {
        if i % width + 1 < width {
            compare(i, i + 1);
        }
        if i + width < depth.len() {
            compare(i, i + width);
        }
    }
    let keep = shrink(&keep, width);
    let known = depth.iter().zip(keep);
    known.map(|(&d, keep)| keep.then_some(d)).collect()
}

/// Keeps only pixels whose neighbours up to [`MARGIN`] away are all kept.
fn shrink(keep: &[bool], width: usize) -> Vec<bool> {
    let lost_nearby = |lost: &[bool], step: usize, is_same_line: &dyn Fn(usize, usize) -> bool| {
        let near = |i: usize| {
            let before = (1..=MARGIN).filter_map(move |n| i.checked_sub(n * step));
            before.chain((1..=MARGIN).map(move |n| i + n * step))
        };
        let is_lost =
            |i: usize| lost[i] || near(i).any(|j| j < lost.len() && is_same_line(i, j) && lost[j]);
        (0..lost.len()).map(is_lost).collect::<Vec<_>>()
    };
    let lost: Vec<_> = keep.iter().map(|keep| !keep).collect();
    let lost = lost_nearby(&lost, 1, &|i, j| i / width == j / width);
    let lost = lost_nearby(&lost, width, &|_, _| true);
    lost.iter().map(|lost| !lost).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDTH: usize = 40;
    const FOCAL: f64 = 1_800.0;

    fn image(depth: impl Fn(usize, usize) -> f64) -> Vec<f64> {
        (0..WIDTH * WIDTH)
            .map(|i| depth(i % WIDTH, i / WIDTH))
            .collect()
    }

    /// Depth change per pixel of a surface tilted by this many degrees.
    fn slope(degrees: f64) -> f64 {
        250.0 / FOCAL * degrees.to_radians().tan()
    }

    #[test]
    fn keeps_normal_surfaces_and_removes_steep_ones() {
        for (degrees, is_kept) in [(0.0, true), (60.0, true), (80.0, false)] {
            let across = image(|x, _| 250.0 + slope(degrees) * x as f64);
            let down = image(|_, y| 250.0 + slope(degrees) * y as f64);
            for depth in [across, down] {
                let cleaned = remove_steep_parts(&depth, WIDTH, FOCAL);
                assert!(cleaned.iter().all(|d| d.is_some() == is_kept), "{degrees}");
            }
        }
    }

    #[test]
    fn removes_only_the_edge_between_near_and_far() {
        let depth = image(|x, _| if x < 20 { 250.0 } else { 300.0 });
        let cleaned = remove_steep_parts(&depth, WIDTH, FOCAL);
        for (i, value) in cleaned.iter().enumerate() {
            assert_eq!(
                value.is_none(),
                (19 - MARGIN..=20 + MARGIN).contains(&(i % WIDTH))
            );
        }
    }

    #[test]
    fn unknown_pixels_take_only_a_margin_with_them() {
        let depth = image(|x, _| if x == 10 { 0.0 } else { 250.0 });
        let cleaned = remove_steep_parts(&depth, WIDTH, FOCAL);
        for (i, value) in cleaned.iter().enumerate() {
            assert_eq!(value.is_none(), (i % WIDTH).abs_diff(10) <= MARGIN);
        }
    }
}
