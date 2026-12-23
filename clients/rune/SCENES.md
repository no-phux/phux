# Scenes

A scene is a WGSL fragment program the app runs over its whole window. It
receives the window as a picture and one number, `cover`, and returns every
pixel. Rune compiles and runs it (`El::shader`); the app only says how covered
the window is.

**Just the Terminal UI** (⌥⇧⌘T, Ctrl+Alt+Shift+T on Linux, or the command
palette) is the first thing that plays one. The scene covers the window, the
window swaps to a single pane running the terminal UI, and the scene clears.
The same command, or detaching in the terminal UI, plays it back.

## Pick one

The palette lists **Terminal UI Scene: …** rows for every scene — Pixels (the
default), CRT, Melt, each script of your own, and None, which switches at
once. Reduce Motion and the Off animation style switch at once too.

## Write one

Put `NAME.wgsl` in the `scenes` folder beside `config.toml`
(`~/.config/phux/scenes/`). It appears in the palette under its name. A file
named after a built-in replaces it. A script over 64 KiB doesn't load, and one
that doesn't compile plays nothing; the window switches with no cover.

```wgsl
// Fade to the ground and back.
@fragment
fn fs_main(in: RuneShaderIn) -> @location(0) vec4<f32> {
    let cover = rune_param(0u);
    let ground = rune_linear_to_srgb(vec3<f32>(rune_param(4u), rune_param(5u), rune_param(6u)));
    let window = rune_sample_srgb(in.uv).rgb;
    return rune_from_srgb(vec4<f32>(mix(window, ground, cover), 1.0));
}
```

| Input | What it is |
| --- | --- |
| `rune_param(0u)` | `cover`: 0 with the window clear, 1 with it covered. It runs 0 to 1, holds at 1 while the window swaps, then runs back to 0. |
| `rune_param(1u)` | 0 while the old window leaves, 1 while the new one arrives, for a scene that comes back differently than it went. |
| `rune_param(2u)` | A seed, different each time, for randomness. |
| `rune_param(4u)` to `6u` | The ground colour, linear RGB. |
| `rune_param(8u)` to `10u` | The text colour, linear RGB. |
| `in.uv` | This pixel, 0 to 1 across the window. |
| `rune_sample_srgb(uv)` | The window's own pixel at `uv`. |
| `u_rune.pixel_size`, `u_rune.scale` | The window in pixels, and pixels per point. |

Two rules keep a scene honest. At `cover` 0 pass the window through unchanged
(the example returns `rune_from_srgb(rune_sample_srgb(in.uv))`), or the first
and last frames jump. At `cover` 1 return only the ground, or the swap
underneath shows.

The built-in scenes are the examples: [`pixels`](./src/features/scenes/pixels.wgsl),
[`crt`](./src/features/scenes/crt.wgsl) and
[`melt`](./src/features/scenes/melt.wgsl). Rune's own prelude (the `rune_*`
helpers and `u_rune`) is described on
[`El::shader`](https://github.com/anomalyco/rune/tree/dev/crates/rune-el/src/el/shader.rs).
