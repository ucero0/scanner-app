// Draws every point as a small round dot that always faces the viewer.

struct View {
    matrix: mat4x4<f32>,
    // Width and height of the view in pixels.
    size: vec2<f32>,
    // Pixels covered by a dot at a distance of 1 mm.
    dot_size: f32,
    // Smallest dot in pixels, so that distant points stay visible.
    min_dot_size: f32,
}

@group(0) @binding(0) var<uniform> view: View;

struct Dot {
    @builtin(position) position: vec4<f32>,
    @location(0) corner: vec2<f32>,
    @location(1) color: vec3<f32>,
}

@vertex
fn place_dot(
    @builtin(vertex_index) index: u32,
    @location(0) position: vec3<f32>,
    @location(1) color: vec4<f32>,
) -> Dot {
    let corner = vec2<f32>(f32(index & 1u), f32(index >> 1u)) * 2.0 - 1.0;
    let center = view.matrix * vec4<f32>(position, 1.0);
    // After projection, w is the distance from the camera.
    let pixels = max(view.dot_size / center.w, view.min_dot_size);
    var point: Dot;
    point.position = center + vec4<f32>(corner * pixels / view.size * center.w, 0.0, 0.0);
    point.corner = corner;
    point.color = color.rgb;
    return point;
}

@fragment
fn paint_dot(point: Dot) -> @location(0) vec4<f32> {
    let edge = dot(point.corner, point.corner);
    if edge > 1.0 {
        discard;
    }
    // Darker edges make neighbouring dots easier to tell apart.
    return vec4<f32>(point.color * (1.0 - 0.45 * edge), 1.0);
}
