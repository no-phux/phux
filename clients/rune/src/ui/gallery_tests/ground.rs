//! The window's grounds: flat, the gradient and a picture, in the house
//! look's two modes, and flat again where the person asked for contrast.

use std::sync::Arc;

use super::{GALLERY, Locale, Look, paint, settle, window};
use crate::desk::{Desk, Ground};

/// A picture loud enough to show what the veil does: three hues swept
/// across, a bright disc off centre.
fn picture(cache: &rune::ImageCache) -> rune::Image {
    const W: u32 = 320;
    const H: u32 = 200;
    let mut rgba = Vec::with_capacity((W * H * 4) as usize);
    for y in 0..H {
        for x in 0..W {
            let (u, v) = (f64::from(x) / f64::from(W), f64::from(y) / f64::from(H));
            let disc = ((u - 0.7).powi(2) * 2.6 + (v - 0.35).powi(2)) < 0.03;
            let channel = |c: f64| {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let byte = (c.clamp(0.0, 1.0) * 255.0) as u8;
                byte
            };
            let (r, g, b) = if disc {
                (1.0, 0.92, 0.6)
            } else {
                (0.9 * u + 0.1, 0.25 + 0.5 * v, 0.95 - 0.7 * u)
            };
            rgba.extend([channel(r), channel(g), channel(b), 255]);
        }
    }
    cache.rgba(W, H, rgba)
}

fn has(rt: &rune::Runtime<Desk>, key: &str) -> bool {
    (rt.elements().into_iter()).any(|e| e.key.as_deref() == Some(key))
}

#[test]
fn gallery_ground_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    for look in [Look::HouseDark, Look::HouseLight] {
        let tag = look.tag();
        let fresh = || window(GALLERY, look.dark(), look.theme(), Locale::En);

        let mut rt = fresh();
        settle(&mut rt);
        assert!(!has(&rt, "ground-gradient") && !has(&rt, "ground-picture"));
        paint(gpu, &mut rt, GALLERY, &format!("ground-flat-{tag}"));

        let mut rt = fresh();
        rt.update(|d, _| d.set_ground(Ground::Gradient));
        settle(&mut rt);
        assert!(has(&rt, "ground-gradient"), "{tag}: the gradient draws");
        paint(gpu, &mut rt, GALLERY, &format!("ground-gradient-{tag}"));

        let mut rt = fresh();
        rt.update(|d, _| {
            let cache = rune::ImageCache::new(Arc::new(|| {}));
            d.settings_ui.ground_art.0 = Some(picture(&cache));
            d.settings.ground = Ground::Image;
        });
        settle(&mut rt);
        assert!(has(&rt, "ground-picture"), "{tag}: the picture draws");
        paint(gpu, &mut rt, GALLERY, &format!("ground-image-{tag}"));

        // More contrast asked for: the picked ground gives way to flat.
        rt.set_system_increased_contrast(true);
        settle(&mut rt);
        assert!(!has(&rt, "ground-picture"), "{tag}: flat under contrast");
    }
}
