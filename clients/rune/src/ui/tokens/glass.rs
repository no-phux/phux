//! Glass: where it draws, its blur and tint, and the one place a
//! view gets a backdrop blur.

use phux_design::Rgba8;
use phux_design::tokens as tok;
use rune::{Color, El};

use super::{Paint, Tokens};

/// The trace name every glass panel carries ([`Tokens::glass_panel`]).
pub(crate) const GLASS_TRACE: &str = "phux-glass";

/// A surface glass may draw on (`material.glass.where`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GlassSurface {
    /// The find bar.
    Floating,
    /// The open modal surface: the palette, the inbox.
    Overlay,
    /// The phone's Sessions drawer, its one blur.
    PhoneBar,
    /// A desktop toast.
    Toast,
}

impl GlassSurface {
    const fn key(self) -> &'static str {
        match self {
            Self::Floating => "floating",
            Self::Overlay => "overlay",
            Self::PhoneBar => "phone_bar",
            Self::Toast => "toast",
        }
    }

    const fn blur(self) -> f32 {
        let b = tok::MATERIAL.glass.blur;
        match self {
            Self::Floating => b.floating,
            Self::Overlay => b.overlay,
            Self::PhoneBar => b.phone_bar,
            Self::Toast => b.toast,
        }
    }
}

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

    /// Glass for `surface` over `layer`: its backdrop blur and the layer as
    /// a tint, or `None` where it draws opaque. Glass draws only on
    /// the surfaces `material.glass.where` lists, never under increased
    /// contrast, reduce transparency or forced colours, and never thinner
    /// than the verified floor. A desktop surface's tint follows the
    /// `Settings.glass` slider; the phone, which has no slider, keeps the
    /// look's authored tint.
    pub(crate) fn glass(&self, surface: GlassSurface, layer: Rgba8) -> Option<(f32, Color)> {
        let glass = tok::MATERIAL.glass;
        if !self.glass_allowed() || !glass.r#where.contains(&surface.key()) {
            return None;
        }
        let alpha = match surface {
            GlassSurface::PhoneBar => {
                let (tint, min) = if self.dark() {
                    (glass.tint.dark.alpha, glass.tint_min.dark)
                } else {
                    (glass.tint.light.alpha, glass.tint_min.light)
                };
                tint.max(min)
            }
            _ => self.glass_tint_alpha(self.glass),
        };
        (alpha < 1.0).then(|| (surface.blur(), self.alpha(layer.paint(), alpha)))
    }

    /// `panel` as glass for `surface` over `layer` ([`Self::glass`]),
    /// traced as [`GLASS_TRACE`] so the budget test can count it;
    /// else filled with `opaque`. The one place a view gets a backdrop blur.
    pub(crate) fn glass_panel(
        &self,
        panel: El,
        surface: GlassSurface,
        layer: Rgba8,
        opaque: Rgba8,
    ) -> El {
        self.glass_panel_thick(panel, surface, layer, opaque, 1.0)
    }

    /// [`Self::glass_panel`] only `thick` (0 to 1) of the way there: its
    /// blur and tint thinned together, as glass frosting over; an opaque
    /// panel fades instead.
    pub(crate) fn glass_panel_thick(
        &self,
        panel: El,
        surface: GlassSurface,
        layer: Rgba8,
        opaque: Rgba8,
        thick: f32,
    ) -> El {
        let thick = thick.clamp(0.0, 1.0);
        match self.glass(surface, layer) {
            Some((blur, tint)) => panel
                .backdrop_blur(blur * thick)
                .fill(tint.alpha(tint.a * thick))
                .trace_name(GLASS_TRACE),
            None if thick < 1.0 => panel.fill(opaque.paint()).opacity(thick),
            None => panel.fill(opaque.paint()),
        }
    }

    /// `panel` lit as liquid glass: a specular rim, bright along the top
    /// edge and fading to the look's base border at the foot, over a sheen
    /// that catches the top of the glass and is gone by its middle, both
    /// under the panel's children. The plain rim where glass may not draw
    /// (increased contrast, reduce transparency, forced colours).
    pub(crate) fn glass_sheen(&self, panel: El) -> El {
        let hairline = self.space.hairline;
        let base = self.roles.border.base.paint();
        if !self.glass_allowed() {
            return panel.border(hairline, base);
        }
        // A highlight is lighter than the glass in both modes: the light
        // text ink in the dark look, white in the light one.
        let (light, rim, veil) = if self.dark() {
            (self.roles.text.text.paint(), 0.30, 0.07)
        } else {
            (Color::WHITE, 0.95, 0.22)
        };
        let clear = self.alpha(light, 0.0);
        panel
            .linear_gradient(
                std::f32::consts::PI,
                [(0.0, self.alpha(light, veil)), (0.55, clear), (1.0, clear)],
            )
            .border_gradient(hairline, self.alpha(light, rim), base)
    }

    /// The ground a desktop sheet's scrim draws: `layer.scrim` frosted with
    /// the overlay glass's blur (`material.glass.blur.overlay`), so the
    /// window it holds back reads as behind glass, not greyed over. Flat
    /// where glass may not draw: increased contrast, reduce transparency
    /// and forced colours.
    pub(crate) fn frosted_scrim(&self, base: El) -> El {
        let base = base.fill(self.roles.layer.scrim.paint());
        if self.glass_allowed() {
            base.backdrop_blur(tok::MATERIAL.glass.blur.overlay)
        } else {
            base
        }
    }

    /// The glass tint's alpha for the `Settings.glass` fraction `g`:
    /// `1 − g·(1 − tint_min)`, so full glass stops at the verified floor
    ///. Opaque when glass may not draw.
    pub(crate) fn glass_tint_alpha(&self, g: f32) -> f32 {
        if !self.glass_allowed() || g <= 0.0 {
            return 1.0;
        }
        let min = tok::MATERIAL.glass.tint_min;
        let floor = if self.dark() { min.dark } else { min.light };
        1.0 - g.clamp(0.0, 1.0) * (1.0 - floor)
    }
}
