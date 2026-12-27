//! Glass: where it draws, its blur and tint, and the one place a
//! view gets a backdrop blur.

use phux_design::Rgba8;
use phux_design::tokens as tok;
use rune::{Color, El};

use super::{Paint, Tokens};

/// The trace name every glass panel carries ([`Tokens::glass_panel`]).
pub(crate) const GLASS_TRACE: &str = "phux-glass";

impl Tokens {
    /// Glass may draw: off under increased contrast and reduce
    /// transparency.
    pub(crate) const fn glass_allowed(&self) -> bool {
        self.depth > 0.0 && !self.increased_contrast && !self.reduce_transparency && !self.forced
    }

    /// The layer the look tints glass with (`material.glass.tint`).
    pub(crate) fn glass_tint_layer(&self) -> Rgba8 {
        let tint = tok::MATERIAL.glass.tint;
        let layer = if self.dark() { tint.dark } else { tint.light }.layer;
        let l = &self.roles.layer;
        match layer {
            "ground" => l.ground,
            "raised" => l.raised,
            "overlay" => l.overlay,
            other => {
                debug_assert_eq!(other, "sidebar", "glass tints a layer");
                l.sidebar
            }
        }
    }

    /// Glass over `layer`: its backdrop blur and the layer as a tint, or
    /// `None` where it draws opaque. The phone's Sessions drawer is the one
    /// blur. It is never thinner than the verified floor, and never there
    /// under increased contrast, reduce transparency or forced colours.
    pub(crate) fn glass(&self, layer: Rgba8) -> Option<(f32, Color)> {
        let glass = tok::MATERIAL.glass;
        if !self.glass_allowed() || !glass.r#where.contains(&"phone_bar") {
            return None;
        }
        let (tint, min) = if self.dark() {
            (glass.tint.dark.alpha, glass.tint_min.dark)
        } else {
            (glass.tint.light.alpha, glass.tint_min.light)
        };
        let alpha = tint.max(min);
        (alpha < 1.0).then(|| (glass.blur.phone_bar, self.alpha(layer.paint(), alpha)))
    }

    /// `panel` as glass over `layer` ([`Self::glass`]), traced as
    /// [`GLASS_TRACE`] so the budget test can count it; else filled with
    /// `opaque`. The one place a view gets a backdrop blur.
    pub(crate) fn glass_panel(&self, panel: El, layer: Rgba8, opaque: Rgba8) -> El {
        match self.glass(layer) {
            Some((blur, tint)) => panel.backdrop_blur(blur).fill(tint).trace_name(GLASS_TRACE),
            None => panel.fill(opaque.paint()),
        }
    }
}
