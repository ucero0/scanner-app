// Draws every point as a small round dot that always faces the viewer.

struct View {
    matrix: mat4x4<f32>,
    // Width and height of the view in pixels.
    size: vec2<f32>,
    // Heights with the first and last colour, in millimetres.
    heights: vec2<f32>,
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

// From low to high: blue, green, yellow, orange.
fn height_color(height: f32) -> vec3<f32> {
    let blue = vec3<f32>(0.275, 0.412, 0.784);
    let green = vec3<f32>(0.196, 0.686, 0.627);
    let yellow = vec3<f32>(0.882, 0.824, 0.373);
    let orange = vec3<f32>(0.941, 0.510, 0.235);
    let range = max(view.heights.y - view.heights.x, 0.001);
    let place = clamp((height - view.heights.x) / range, 0.0, 1.0) * 3.0;
    let low = mix(blue, green, clamp(place, 0.0, 1.0));
    let middle = mix(low, yellow, clamp(place - 1.0, 0.0, 1.0));
    return mix(middle, orange, clamp(place - 2.0, 0.0, 1.0));
}

@vertex
fn place_dot(
    @builtin(vertex_index) index: u32,
    @location(0) position: vec3<f32>,
) -> Dot {
    let corner = vec2<f32>(f32(index & 1u), f32(index >> 1u)) * 2.0 - 1.0;
    let center = view.matrix * vec4<f32>(position, 1.0);
    // After projection, w is the distance from the camera.
    let pixels = max(view.dot_size / center.w, view.min_dot_size);
    var point: Dot;
    point.position = center + vec4<f32>(corner * pixels / view.size * center.w, 0.0, 0.0);
    point.corner = corner;
    point.color = height_color(position.z);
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
