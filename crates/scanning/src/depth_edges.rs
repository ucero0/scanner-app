//! Removes unreliable depth at the edges of objects (story H-03).
//!
//! The scanner smooths its depth image, so at an edge it draws a thin false
//! surface from the front to whatever is behind.

/// Surfaces tilted further away from the camera than this, in degrees, are left
/// out. Another view sees them better.
const STEEPEST: f64 = 75.0;
/// A step of this many millimetres between two neighbours is an edge.
const EDGE_STEP: f64 = 2.0;
/// Pixels this close to an edge or a wide gap are left out too. Their depth is
/// less exact, and their colour can come from the background. Dark surfaces
/// have many tiny gaps, which cost no more than themselves.
const MARGIN: usize = 3;

/// `depth` holds millimetres, row by row, with 0 where it is unknown. `focal` is
/// the focal length in pixels.
pub(crate) fn remove_steep_parts(depth: &[f64], width: usize, focal: f64) -> Vec<Option<f64>> {
    let limit = STEEPEST.to_radians().tan() / focal;
    let mut lost: Vec<_> = depth.iter().map(|&d| d <= 0.0).collect();
    let mut edges = vec![false; depth.len()];
    let mut compare = |a: usize, b: usize| {
        let (near, far) = (depth[a].min(depth[b]), depth[a].max(depth[b]));
        if near > 0.0 {
            let step = far - near;
            lost[a] |= step > limit * near;
            lost[b] |= step > limit * near;
            edges[a] |= step > EDGE_STEP;
            edges[b] |= step > EDGE_STEP;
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
    // Only gaps wider than twice the margin survive the shrinking.
    let found: Vec<_> = lost.iter().map(|lost| !lost).collect();
    let wide_gaps: Vec<_> = grow(&found, width, MARGIN).iter().map(|g| !g).collect();
    let around_gaps = grow(&wide_gaps, width, 2 * MARGIN);
    let around_edges = grow(&edges, width, MARGIN);
    let keep = |i: usize| !(lost[i] || around_gaps[i] || around_edges[i]);
    (0..depth.len())
        .map(|i| keep(i).then_some(depth[i]))
        .collect()
}

/// Marks everything up to `reach` pixels away from a marked pixel, in a square.
fn grow(marked: &[bool], width: usize, reach: usize) -> Vec<bool> {
    let across: Vec<_> = (0..marked.len())
        .map(|i| {
            let row = i - i % width;
            let (from, to) = (
                i.saturating_sub(reach).max(row),
                (i + reach + 1).min(row + width),
            );
            marked[from..to].contains(&true)
        })
        .collect();
    let height = marked.len() / width;
    (0..marked.len())
        .map(|i| {
            let (x, y) = (i % width, i / width);
            let mut rows = y.saturating_sub(reach)..(y + reach + 1).min(height);
            rows.any(|row| across[row * width + x])
        })
        .collect()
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
    fn only_wide_gaps_take_a_margin_with_them() {
        for (gap, margin) in [(2, 0), (10, MARGIN)] {
            let depth = image(|x, _| {
                if (15..15 + gap).contains(&x) {
                    0.0
                } else {
                    250.0
                }
            });
            let cleaned = remove_steep_parts(&depth, WIDTH, FOCAL);
            let left_out = 15 - margin..15 + gap + margin;
            for (i, value) in cleaned.iter().enumerate() {
                assert_eq!(value.is_none(), left_out.contains(&(i % WIDTH)), "{gap}");
            }
        }
    }
}
