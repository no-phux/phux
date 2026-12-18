//! The window's ground and the materials that sit on it.
//!
//! Flat is the sidebar layer, edge to edge: the title band, the sidebar and
//! the gutters between panes are one surface, and pane cards float on it.
//! A gradient warms that layer toward the theme's accent across the whole
//! window; a picture covers it under a veil of the same layer, thick
//! enough that the chrome's text keeps its contrast. Either shows through
//! the sidebar, which then paints nothing of its own. Liquid Glass, when
//! on, is the ground instead. Increased contrast and forced colours draw
//! flat.

use phux_design::solve::mix;
use rune::{Color, El, el};

use super::{Paint, Tokens};
use crate::desk::{Desk, Ground};
use crate::ui::Cover;

/// How far the gradient's far corner leans toward the accent, and how far
/// its foot settles toward the terminal's ground.
const ACCENT_LEAN: f64 = 0.28;
const FOOT_SETTLE: f64 = 0.45;
/// The gradient's heading: from the top leading corner down and across.
const HEADING: f32 = 2.2;

/// The veil over a picture, as the sidebar layer's alpha. Dark chrome
/// keeps its contrast over a thinner veil than light chrome does.
const VEIL_DARK: f32 = 0.74;
const VEIL_LIGHT: f32 = 0.82;

/// The ground `desk` draws under these tokens: a picked ground gives way
/// to flat where the person asked for more contrast.
pub(in crate::ui) fn shown(desk: &Desk, t: &Tokens) -> Ground {
    if t.increased_contrast || t.forced {
        Ground::Flat
    } else {
        desk.ground()
    }
}

/// Whether the sidebar paints its own fill: only on a flat ground with no
/// glass behind it. Anything else shows through.
pub(in crate::ui) fn sidebar_fills(desk: &Desk, t: &Tokens) -> bool {
    shown(desk, t) == Ground::Flat && t.glass_tint_alpha(desk.glass()) >= 1.0
}

/// The sidebar's own surface on `rail`: the flat sidebar layer, or nothing
/// where the window's ground shows through it.
pub(in crate::ui) fn sidebar(rail: El, desk: &Desk, t: &Tokens) -> El {
    if sidebar_fills(desk, t) {
        rail.fill(t.roles.layer.sidebar.paint())
    } else {
        rail
    }
}

/// `root` as the window's ground.
pub(in crate::ui) fn window(root: El, desk: &Desk, t: &Tokens) -> El {
    let layer = t.roles.layer.sidebar;
    let glass = desk.glass();
    if t.glass_tint_alpha(glass) < 1.0 {
        return glassed(root, layer.paint(), glass, t);
    }
    match shown(desk, t) {
        Ground::Flat => root.fill(layer.paint()),
        Ground::Gradient => {
            let accent = mix(layer.rgb(), t.roles.accent.accent.rgb(), ACCENT_LEAN).paint();
            let foot = mix(layer.rgb(), t.roles.layer.ground.rgb(), FOOT_SETTLE).paint();
            root.fill(layer.paint()).child(
                el().key("ground-gradient")
                    .cover()
                    .inert()
                    .linear_gradient(HEADING, [(0.0, layer.paint()), (0.55, accent), (1.0, foot)]),
            )
        }
        Ground::Image => root
            .fill(layer.paint())
            .clip_rounded(0.0)
            .children(picture(desk, t)),
    }
}

/// The picture, scaled to cover the window and centred, under its veil.
fn picture(desk: &Desk, t: &Tokens) -> Option<El> {
    let (image, [w, h]) = desk.ground_picture()?;
    let (window_w, window_h) = (desk.window_w, desk.window_height());
    if window_w <= 0.0 || window_h <= 0.0 {
        return None;
    }
    #[allow(clippy::cast_precision_loss)]
    let (w, h) = (w as f32, h as f32);
    let scale = (window_w / w).max(window_h / h);
    let (draw_w, draw_h) = (w * scale, h * scale);
    let veil = if t.dark() { VEIL_DARK } else { VEIL_LIGHT };
    Some(
        el().key("ground-picture")
            .cover()
            .inert()
            .a11y_hidden()
            .child(
                el().absolute((window_w - draw_w) / 2.0, (window_h - draw_h) / 2.0)
                    .size(draw_w, draw_h)
                    .pixels(image.pixels()),
            )
            .child(
                el().cover()
                    .fill(t.alpha(t.roles.layer.sidebar.paint(), veil)),
            ),
    )
}

/// `root` filled with `tint`, or the system's glass under `tint` at the
/// alpha the `glass` fraction gives (`Tokens::glass_tint_alpha`), composed
/// blend-correct (`Tokens::alpha`). The material replaces a node's own
/// fill, so the tint is its first child.
pub(in crate::ui) fn glassed(root: El, tint: Color, glass: f32, t: &Tokens) -> El {
    let alpha = t.glass_tint_alpha(glass);
    if alpha >= 1.0 {
        return root.fill(tint);
    }
    root.system_material(rune::SystemMaterial::Glass)
        .child(el().cover().fill(t.alpha(tint, alpha)).inert())
}
