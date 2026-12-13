struct Output {
    @builtin(position) position: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) half_size: vec2<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
    @location(4) kind: vec2<f32>,
}

@group(0) @binding(0) var<uniform> viewport: vec4<f32>;
@group(0) @binding(1) var atlas: texture_2d<f32>;
@group(0) @binding(2) var font_sampler: sampler;

@vertex
fn vertex_main(
    @location(0) pixel: vec2<f32>, @location(1) local: vec2<f32>,
    @location(2) half_size: vec2<f32>, @location(3) uv: vec2<f32>,
    @location(4) color: vec4<f32>, @location(5) kind: vec2<f32>,
) -> Output {
    let p = pixel / viewport.xy;
    return Output(vec4(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0),
        local, half_size, uv, color, kind);
}

@fragment
fn fragment_main(input: Output) -> @location(0) vec4<f32> {
    var coverage: f32;
    if input.kind.y > 0.5 {
        coverage = textureSampleLevel(atlas, font_sampler, input.uv, 0.0).r;
    } else {
        let edge = abs(input.local) - input.half_size + input.kind.x;
        let distance = length(max(edge, vec2(0.0))) + min(max(edge.x, edge.y), 0.0) - input.kind.x;
        coverage = 1.0 - smoothstep(-0.75, 0.75, distance);
    }
    return vec4(input.color.rgb, input.color.a * coverage);
}
