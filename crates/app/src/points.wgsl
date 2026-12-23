// Draws points as round dots that always face the viewer, and markers as flat
// discs lying on the plate.

struct View {
    matrix: mat4x4<f32>,
    // Width and height of the view in pixels.
    size: vec2<f32>,
    // Diameter of a marker in millimetres.
    marker_size: f32,
    // Distant markers are drawn larger than they are, to stay visible: this
    // much for every millimetre of distance.
    marker_growth: f32,
    // How to colour points. The last value is 0 for their own colour, 1 for the
    // colour in the first three and 2 for the ramp.
    paint: vec4<f32>,
    // Positions with the first and last colour in millimetres, along which axis,
    // and the diameter of a dot in pixels.
    ramp: vec4<f32>,
    // Direction to the viewer, where the light comes from. The last value is 0
    // without shade.
    light: vec4<f32>,
    // Only points between these are drawn.
    lowest: vec4<f32>,
    highest: vec4<f32>,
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

// The colours of SolidCraft's ramp, from low to high: blue, cyan, green, yellow
// and red. `RAMP` in cloud_look.rs is the same.
fn ramp_color(place: f32) -> vec3<f32> {
    var colors = array<vec3<f32>, 5>(
        vec3(40.0, 70.0, 200.0), vec3(30.0, 170.0, 230.0), vec3(60.0, 200.0, 90.0),
        vec3(240.0, 220.0, 60.0), vec3(230.0, 70.0, 50.0));
    let part = clamp(place, 0.0, 1.0) * 4.0;
    let first = min(u32(part), 3u);
    return mix(colors[first], colors[first + 1u], part - f32(first)) / 255.0;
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
    let pixels = max(view.ramp.w, 1.0);
    var point: Dot;
    point.position = center + vec4<f32>(corner * pixels / view.size * center.w, 0.0, 0.0);
    if any(position < view.lowest.xyz) || any(position > view.highest.xyz) {
        // All corners in one place outside the view, so nothing is drawn.
        point.position = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    }
    // A disc of under two pixels would lose its middle, so that is a square.
    point.corner = corner * select(1.0, 0.0, pixels < 2.0);
    if view.paint.w < 0.5 {
        point.color = color.rgb;
    } else if view.paint.w < 1.5 {
        point.color = view.paint.rgb;
    } else {
        let range = max(view.ramp.y - view.ramp.x, 0.001);
        point.color = ramp_color((position[u32(view.ramp.z)] - view.ramp.x) / range);
    }
    // Without a direction there is no shade.
    if view.light.w > 0.5 && length(normal.xyz) > 0.5 {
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
    if dot(point.corner, point.corner) > 1.0 {
        discard;
    }
    return vec4<f32>(point.color, 1.0);
}
