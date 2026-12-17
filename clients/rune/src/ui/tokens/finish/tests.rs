use super::*;
use crate::ui::tokens::Inputs;

/// Sample the same midtone on a raised key and in a well. Use the app's
/// compositing path so a renderer change that hides either bevel is visible.
fn samples(inputs: &Inputs) -> [[u8; 3]; 2] {
    let t = Tokens::resolve(inputs);
    let face = || {
        rune::el()
            .size(40.0, 40.0)
            .fill(t.roles.border.control.paint())
    };
    let view = rune::row()
        .child(t.key_finish(face()))
        .child(t.well(face()));
    let mut rt = crate::test_support::runtime(
        view,
        |v, _| v.clone(),
        (80.0, 40.0),
        rune::Env::new(inputs.dark, 1.0),
    );
    rt.set_srgb_blend(true);
    rt.frame(0.0);
    let gpu = crate::test_support::gpu();
    let format = rune::render::OFFSCREEN_FORMAT.remove_srgb_suffix();
    let mut renderer = rune::render::Renderer::new(&gpu.device, format);
    renderer.set_srgb_blend(true);
    let pixels = crate::ui::offscreen_as_app_with_renderer(gpu, &mut renderer, &mut rt, (80, 40));
    [20_usize, 60].map(|x| [1_usize, 20, 38].map(|y| pixels[(y * 80 + x) * 4]))
}

#[test]
fn keys_and_wells_reflect_the_same_light_in_opposite_directions() {
    for dark in [true, false] {
        let [key, well] = samples(&Inputs::system(dark));
        assert!(key[0] > key[1] && key[1] > key[2], "key: {key:?}");
        assert!(well[0] < well[1] && well[1] < well[2], "well: {well:?}");
        assert_eq!(key[1], well[1], "no wash under labels");
    }
}

#[test]
fn system_readability_modes_keep_flat_control_faces() {
    let mut contrast = Inputs::system(true);
    contrast.increased_contrast = true;
    let mut opaque = Inputs::system(false);
    opaque.reduce_transparency = true;
    let mut forced = Inputs::system(true);
    forced.forced = Some(super::super::forced::Forced::from(
        crate::test_support::visual::forced_colors(true),
    ));
    for inputs in [contrast, opaque, forced] {
        for sample in samples(&inputs) {
            assert_eq!(sample, [sample[1]; 3]);
        }
    }
}
