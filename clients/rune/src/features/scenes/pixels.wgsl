// Pixels: the picture coarsens into fat pixels, loses its colours, and the
// blocks drop out one by one until only the ground is left.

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
    let px = in.uv * u_rune.pixel_size;
    // Blocks double as they grow, so each nests in the next: 4, 8, 16, 32 points.
    let step = clamp(ceil(cover * 4.0), 1.0, 4.0);
    let block = pow(2.0, step + 1.0) * u_rune.scale;
    let centre = (floor(px / block) + 0.5) * block / u_rune.pixel_size;
    var c = rune_sample_srgb(centre).rgb;
    // Fewer colours, counted from the ground so the ground itself stays put.
    let levels = mix(10.0, 3.0, cover);
    c = ground + floor((c - ground) * levels + 0.5) / levels;
    // The dropout keeps one grid, the largest block, so a hole never moves.
    let cell = floor(px / (32.0 * u_rune.scale));
    if (hash(cell + rune_param(2u)) < smoothstep(0.3, 1.0, cover)) {
        c = ground;
    }
    return rune_from_srgb(vec4<f32>(c, 1.0));
}
