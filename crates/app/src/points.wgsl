// Draws points as round dots that always face the viewer, and markers as flat
// discs lying on the plate.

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
    // Diameter of a marker in millimetres.
    marker_size: f32,
    // Distant markers are drawn larger than they are, to stay visible: this
    // much for every millimetre of distance.
    marker_growth: f32,
    // How to colour points. The last value is 0 for their height, 1 for their own
    // colour and 2 for the colour in the first three.
    paint: vec4<f32>,
    // Direction to the viewer, where the light comes from.
    light: vec4<f32>,
}

@group(0) @binding(0) var<uniform> view: View;

const TURN: f32 = 6.2831853;
// Sides of a disc. MARKER_VERTICES in cloud_view.rs is 12 for each.
const DISC_SIDES: u32 = 32u;
// Compared with the diameter.
const DISC_HEIGHT: f32 = 0.12;
// Brightness of a surface that is seen from the side.
const SIDE_LIGHT: f32 = 0.2;
// The edge and the underside are darker, so that the disc looks solid.
const EDGE_LIGHT: f32 = 0.55;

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
    @location(1) color: vec4<f32>,
    @location(2) normal: vec4<f32>,
) -> Dot {
    let corner = vec2<f32>(f32(index & 1u), f32(index >> 1u)) * 2.0 - 1.0;
    let center = view.matrix * vec4<f32>(position, 1.0);
    // After projection, w is the distance from the camera.
    let pixels = max(view.dot_size / center.w, view.min_dot_size);
    var point: Dot;
    point.position = center + vec4<f32>(corner * pixels / view.size * center.w, 0.0, 0.0);
    point.corner = corner;
    if view.paint.w < 0.5 {
        point.color = height_color(position.z);
    } else if view.paint.w < 1.5 {
        point.color = color.rgb;
    } else {
        point.color = view.paint.rgb;
    }
    // Without a direction there is no shade.
    if length(normal.xyz) > 0.5 {
        let facing = max(dot(normalize(normal.xyz), view.light.xyz), 0.0);
        point.color *= mix(SIDE_LIGHT, 1.0, facing);
    }
    return point;
}

// Every side of the disc has four triangles: top, underside and two for the
// edge. x tells which end of the side a corner is on, or 2 for the middle of
// the disc. y is 1 for the top and 0 for the underside.
const DISC_CORNERS = array<vec2<u32>, 12>(
    vec2(2u, 1u), vec2(0u, 1u), vec2(1u, 1u),
    vec2(2u, 0u), vec2(1u, 0u), vec2(0u, 0u),
    vec2(0u, 1u), vec2(0u, 0u), vec2(1u, 0u),
    vec2(0u, 1u), vec2(1u, 0u), vec2(1u, 1u),
);

@vertex
fn place_marker(
    @builtin(vertex_index) index: u32,
    @location(0) position: vec3<f32>,
    @location(1) color: vec3<f32>,
) -> Dot {
    var corners = DISC_CORNERS;
    let corner = corners[index % 12u];
    let angle = f32(index / 12u + corner.x) / f32(DISC_SIDES) * TURN;
    let reach = select(0.5, 0.0, corner.x == 2u);
    let height = (f32(corner.y) - 0.5) * DISC_HEIGHT;
    let distance = (view.matrix * vec4<f32>(position, 1.0)).w;
    let size = view.marker_size * max(1.0, view.marker_growth * distance);
    let offset = vec3<f32>(reach * cos(angle), reach * sin(angle), height) * size;
    var point: Dot;
    point.position = view.matrix * vec4<f32>(position + offset, 1.0);
    point.corner = vec2<f32>(0.0);
    point.color = color * select(EDGE_LIGHT, 1.0, index % 12u < 3u);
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
