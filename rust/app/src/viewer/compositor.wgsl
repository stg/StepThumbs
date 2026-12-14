struct Frame {
    eye: vec4<f32>,
    forward: vec4<f32>,
    horizontal: vec4<f32>,
    vertical: vec4<f32>,
    viewport: vec4<f32>,
    grid: vec4<f32>,
    grid_spacing: vec4<f32>,
    center: vec4<f32>,
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var model: texture_2d<f32>;
@group(0) @binding(2) var selected: texture_2d<f32>;

@vertex
fn vertex_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let positions = array(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    return vec4(positions[index], 0.0, 1.0);
}

const MAJOR_LINE_HALF_WIDTH: f32 = 0.73;
const ORIGIN_LINE_HALF_WIDTH: f32 = MAJOR_LINE_HALF_WIDTH * 1.5;

fn line_coverage(distance_in_pixels: vec2<f32>, half_width: f32) -> f32 {
    return 1.0 - smoothstep(half_width - 0.5, half_width + 0.5,
        min(distance_in_pixels.x, distance_in_pixels.y));
}

fn grid_line(point: vec2<f32>, footprint: vec2<f32>, spacing: f32, half_width: f32) -> f32 {
    let coordinates = point / spacing;
    let pixel = max(footprint / spacing, vec2(0.00001));
    let line = abs(fract(coordinates + 0.5) - 0.5) / pixel;
    return line_coverage(line, half_width) * (1.0 - smoothstep(0.12, 0.4, max(pixel.x, pixel.y)));
}

fn plane_coordinates(point: vec3<f32>, axis: u32) -> vec2<f32> {
    return select(select(point.xy, point.xz, axis == 1u), point.yz, axis == 0u);
}

fn grid_pair(point: vec2<f32>, footprint: vec2<f32>, steps: vec2<f32>) -> f32 {
    let minor = grid_line(point, footprint, steps.x, 0.46) * 0.33;
    let major = grid_line(point, footprint, steps.y, MAJOR_LINE_HALF_WIDTH) * 0.66;
    return max(minor, major);
}

fn grid_opacity(uv: vec2<f32>) -> f32 {
    if frame.grid.x == 0.0 { return 0.0; }
    let axis = u32(frame.grid.x) - 1u;
    let ndc = vec2(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let offset = frame.horizontal.xyz * ndc.x + frame.vertical.xyz * ndc.y;
    let perspective = frame.grid.z > 0.5;
    let origin = select(frame.eye.xyz + offset, frame.eye.xyz, perspective);
    let ray = select(frame.forward.xyz, normalize(frame.forward.xyz + offset), perspective);
    let ray_rate = ray[axis];
    let safe_rate = select(-1.0, 1.0, ray_rate >= 0.0) * max(abs(ray_rate), 1e-5);
    let distance = -origin[axis] / safe_rate;
    let point = plane_coordinates(origin + ray * distance, axis);
    let delta = point - plane_coordinates(frame.center.xyz, axis);
    let footprint = fwidth(point);
    let blend = frame.grid.w;
    var lines = 0.0;
    if blend < 1.0 {
        lines += grid_pair(point, footprint, frame.grid_spacing.xy) * (1.0 - blend);
    }
    if blend > 0.0 {
        lines += grid_pair(point, footprint, frame.grid_spacing.zw) * blend;
    }
    let origin_lines = line_coverage(abs(point) / max(footprint, vec2(1e-20)), ORIGIN_LINE_HALF_WIDTH) * 0.99;
    let fade = exp(-pow(length(delta) / frame.grid.y * 0.75, 1.25));
    let horizon = smoothstep(0.0, 0.06, abs(ray_rate));
    let near_eye = select(1.0, smoothstep(0.0, frame.grid.y * 0.10, distance), perspective);
    return max(lines, origin_lines) * fade * horizon * near_eye;
}

@fragment
fn fragment_main(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pixel.xy / frame.viewport.xy;
    let background = vec3(1.0);
    let ground = mix(background, vec3(0.12, 0.17, 0.22), grid_opacity(uv));
    let rendered = textureLoad(model, min(vec2<i32>(pixel.xy), vec2<i32>(textureDimensions(model)) - vec2(1)), 0);
    let mask = textureLoad(selected, min(vec2<i32>(pixel.xy), vec2<i32>(textureDimensions(selected)) - vec2(1)), 0).r;
    let color = rendered.rgb + ground * (1.0 - rendered.a);
    return vec4(mix(color, vec3(0.0, 0.1878, 0.6584), mask * 0.36), 1.0);
}
