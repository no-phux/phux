//! Shared element lookup and offscreen rendering for view regression tests.

use crate::desk::Desk;

/// The element keyed `key` in `rt`'s last frame.
pub(crate) fn element(rt: &rune::Runtime<Desk>, key: &str) -> rune::ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("no {key}"))
}

/// How visible the element keyed `key` is in `rt`'s last frame: `None`
/// when it isn't there or is on its way out.
pub(crate) fn seen(rt: &rune::Runtime<Desk>, key: &str) -> Option<f32> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .map(|e| e.opacity)
}

/// Whether any element of `rt`'s last frame says `words`.
pub(crate) fn shows(rt: &rune::Runtime<Desk>, words: &str) -> bool {
    rt.elements()
        .iter()
        .any(|e| e.text.as_deref().is_some_and(|t| t.contains(words)))
}

/// The node keyed `key` in an accessibility tree.
pub(crate) fn keyed<'a>(
    tree: &'a rune::rune_json::Value,
    key: &str,
) -> Option<&'a rune::rune_json::Value> {
    match tree {
        rune::rune_json::Value::Object(fields)
            if fields
                .iter()
                .any(|(field, value)| field.as_str() == "key" && value.as_str() == Some(key)) =>
        {
            Some(tree)
        }
        rune::rune_json::Value::Object(fields) => {
            fields.iter().find_map(|(_, value)| keyed(value, key))
        }
        rune::rune_json::Value::Array(values) => values.iter().find_map(|value| keyed(value, key)),
        _ => None,
    }
}

/// The glass panels `rt`'s last frame draws (`Tokens::glass_panel`),
/// asserting none sits inside a one-layer ancestor: a faded group or a
/// card still scaling in, which would flatten its backdrop.
pub(crate) fn glass_panels(rt: &rune::Runtime<Desk>) -> usize {
    let all = rt.elements();
    let glass: Vec<usize> = (all.iter().enumerate())
        .filter(|(_, e)| e.trace_name == Some(crate::ui::tokens::glass::GLASS_TRACE) && !e.exiting)
        .map(|(i, _)| i)
        .collect();
    for &i in &glass {
        let mut up = Some(i);
        while let Some(j) = up {
            let e = &all[j];
            // A glass's own opacity fades its blur with it; only an
            // ancestor's draws it into one layer.
            let opaque = j == i || e.opacity >= 0.999;
            assert!(
                opaque && (e.scale - 1.0).abs() < 1e-3,
                "glass {:?} under a one-layer ancestor {:?} (opacity {}, scale {})",
                all[i].key,
                e.key,
                e.opacity,
                e.scale
            );
            up = e.parent;
        }
    }
    glass.len()
}

/// `rt`'s last frame painted `size` pixels big through Rune's real
/// renderer, as RGBA.
pub(crate) fn offscreen<S: 'static>(
    gpu: &rune::render::Gpu,
    renderer: &mut rune::render::Renderer,
    rt: &mut rune::Runtime<S>,
    size: (u32, u32),
) -> Vec<u8> {
    let target = rune::render::Offscreen::new(&gpu.device, size.0, size.1);
    paint(gpu, renderer, rt, &target, size, [0.0; 4])
}

/// `rt`'s last frame as the app paints it: blended in sRGB (`App::srgb_blend`,
/// on by default) into a non-sRGB target, so translucent washes land as
/// the brand composited them. The runtime must have built that frame with
/// `Runtime::set_srgb_blend(true)`.
pub(crate) fn offscreen_as_app(
    gpu: &rune::render::Gpu,
    rt: &mut rune::Runtime<Desk>,
    size: (u32, u32),
) -> Vec<u8> {
    let format = rune::render::OFFSCREEN_FORMAT.remove_srgb_suffix();
    let mut renderer = rune::render::Renderer::new(&gpu.device, format);
    renderer.set_srgb_blend(true);
    // This renderer has no preceding uploads, even when the runtime
    // retains cached glyph/icon positions from an earlier capture.
    rt.text.atlas.invalidate();
    offscreen_as_app_with_renderer(gpu, &mut renderer, rt, size)
}

/// Paint the current frame without advancing time. Retain this app-format
/// renderer across staged frames: its uploaded glyph atlas belongs to `rt`.
pub(crate) fn offscreen_as_app_with_renderer<S: 'static>(
    gpu: &rune::render::Gpu,
    renderer: &mut rune::render::Renderer,
    rt: &mut rune::Runtime<S>,
    size: (u32, u32),
) -> Vec<u8> {
    let format = rune::render::OFFSCREEN_FORMAT.remove_srgb_suffix();
    let target = rune::render::Offscreen::with_format(&gpu.device, size.0, size.1, format);
    let clear = rt.clear_color();
    paint(gpu, renderer, rt, &target, size, clear)
}

/// Upload, prepare and draw `rt`'s last frame into `target` over `clear`,
/// then read it back as RGBA.
fn paint<S: 'static>(
    gpu: &rune::render::Gpu,
    renderer: &mut rune::render::Renderer,
    rt: &mut rune::Runtime<S>,
    target: &rune::render::Offscreen,
    size: (u32, u32),
    clear: [f32; 4],
) -> Vec<u8> {
    renderer.upload_images(&gpu.device, &gpu.queue, &mut rt.images);
    // Scroll clips and offsets now live in the frame's spatial node table.
    renderer.set_spatial_nodes(rt.spatial_nodes());
    renderer.prepare_ui(
        &gpu.device,
        &gpu.queue,
        &mut rt.text.atlas,
        &rt.instances,
        size,
    );
    #[expect(
        clippy::default_trait_access,
        reason = "wgpu is not our dependency, so its descriptor is unnamed"
    )]
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    renderer.draw(&mut encoder, &target.view, clear);
    target.copy(&mut encoder);
    renderer.submit(&gpu.queue, encoder);
    target.read(&gpu.device)
}

#[test]
fn a_fresh_app_capture_keeps_glyphs_from_the_preceding_capture() {
    let mut rt = capture_runtime(false);
    // A larger atlas grows the replacement texture and incidentally
    // resends its masks, hiding the missing initial-upload defect.
    assert_eq!(rt.text.atlas.page_count(), 1);
    assert!(rt.text.atlas.page_rows(0) <= 256);
    let gpu = crate::test_support::gpu();
    let first = offscreen_as_app(gpu, &mut rt, (400, 80));
    for key in ["capture-text", "capture-icon"] {
        let [x, y, w, h] = element(&rt, key).rect;
        let xs = crate::num::sat_u32(x)..crate::num::sat_u32(x + w);
        let ys = crate::num::sat_u32(y)..crate::num::sat_u32(y + h);
        let ground = first.as_chunks::<4>().0.last().unwrap();
        assert!(
            first
                .as_chunks::<4>()
                .0
                .iter()
                .enumerate()
                .any(|(index, pixel)| {
                    let index = u32::try_from(index).unwrap();
                    xs.contains(&(index % 400)) && ys.contains(&(index / 400)) && pixel != ground
                }),
            "{key} must contain actual ink, not two equally blank captures"
        );
    }
    let second = offscreen_as_app(gpu, &mut rt, (400, 80));
    assert!(
        first == second,
        "a new capture renderer must receive glyphs already uploaded by the preceding renderer"
    );
    rt.update(|d, _| d.machines.open = true);
    crate::test_support::drive::settle_animations(&mut rt);
    let staged = offscreen_as_app(gpu, &mut rt, (400, 80));
    let mut fresh = capture_runtime(true);
    let expected = offscreen_as_app(gpu, &mut fresh, (400, 80));
    assert!(
        staged == expected,
        "staged captures must retain old masks as well as upload newly rasterized text"
    );
}

fn capture_runtime(edited: bool) -> rune::Runtime<Desk> {
    let mut desk = crate::test_support::window();
    desk.machines.open = edited;
    let mut rt =
        crate::test_support::runtime(desk, capture_view, (400.0, 80.0), rune::Env::new(true, 1.0));
    rt.set_srgb_blend(true);
    rt.set_system_reduced_motion(true);
    crate::test_support::drive::settle_animations(&mut rt);
    rt
}

fn capture_view(desk: &Desk, cx: &mut rune::Cx<Desk>) -> rune::El {
    use crate::ui::tokens::Paint;
    desk.follow_appearance(cx.system_dark());
    crate::ui::tokens::phone::observe(cx);
    let t = crate::ui::phone::page_tokens(desk);
    let words = if desk.machines.open {
        "Fresh masks after edit"
    } else {
        "Capture glyphs"
    };
    rune::row()
        .w_full()
        .h_full()
        .gap(t.space.s2)
        .fill(t.roles.layer.ground.paint())
        .child(
            rune::text(words)
                .key("capture-text")
                .font(t.ty.body)
                .color(t.roles.text.text.paint()),
        )
        .child(
            rune::icon(&crate::ui::icons::CLOSE, t.icon.size.md)
                .key("capture-icon")
                .color(t.roles.text.text.paint()),
        )
}
