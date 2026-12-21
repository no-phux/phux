// CRT: the tube switches off. The picture collapses to a bright line, the
// line to a dot, and the dot fades.

@fragment
fn fs_main(in: RuneShaderIn) -> @location(0) vec4<f32> {
    let cover = clamp(rune_param(0u), 0.0, 1.0);
    if (cover <= 0.0) {
        return rune_sample(in.uv);
    }
    let ground = rune_linear_to_srgb(vec3<f32>(rune_param(4u), rune_param(5u), rune_param(6u)));
    let tall = max(1.0 - smoothstep(0.0, 0.55, cover), 0.004);
    let wide = max(1.0 - smoothstep(0.5, 0.9, cover), 0.003);
    let from_centre = in.uv - vec2<f32>(0.5);
    var c = ground;
    if (abs(from_centre.x) <= wide * 0.5 && abs(from_centre.y) <= tall * 0.5) {
        let source = vec2<f32>(0.5) + from_centre / vec2<f32>(wide, tall);
        c = rune_sample_srgb(source).rgb;
        // Scanlines two points apart, then the phosphor burning white.
        let row = in.uv.y * u_rune.pixel_size.y / u_rune.scale;
        c = c * (0.82 + 0.18 * sin(row * 3.14159265));
        c = mix(c, vec3<f32>(1.0), smoothstep(0.25, 0.55, cover));
    }
    c = mix(c, ground, smoothstep(0.86, 1.0, cover));
    return rune_from_srgb(vec4<f32>(c, 1.0));
}
