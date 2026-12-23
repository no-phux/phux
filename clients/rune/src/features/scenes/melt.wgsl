// Melt: the picture slides off the bottom in columns, each starting when
// it likes and speeding up as it goes.

fn hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}

@fragment
fn fs_main(in: RuneShaderIn) -> @location(0) vec4<f32> {
    let cover = clamp(rune_param(0u), 0.0, 1.0);
    if (cover <= 0.0) {
        return rune_sample(in.uv);
    }
    let ground = rune_linear_to_srgb(vec3<f32>(rune_param(4u), rune_param(5u), rune_param(6u)));
    let column = floor(in.uv.x * u_rune.pixel_size.x / (6.0 * u_rune.scale));
    // Neighbours start close together, so the edge is ragged, not noise.
    let band = floor(column / 4.0);
    let delay = 0.3 * mix(hash(vec2<f32>(band, rune_param(2u))), hash(vec2<f32>(column, rune_param(2u))), 0.35);
    let fall = clamp(cover * 1.3 - delay, 0.0, 1.0);
    let source = vec2<f32>(in.uv.x, in.uv.y - fall * fall);
    var c = ground;
    if (source.y >= 0.0) {
        c = rune_sample_srgb(source).rgb;
    }
    return rune_from_srgb(vec4<f32>(c, 1.0));
}
