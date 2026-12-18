//! The one surface recipe: what a floating panel stands on, its edge,
//! its corners and its lift. A sheet, the palette, a popup, a toast, find
//! and the Inbox each say which, and the recipe draws them in one order.

use rune::{Color, El};

use crate::ui::tokens::{GlassSurface, Paint, Tier, Tokens};

/// What a surface is filled with.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Ground {
    /// A solid fill.
    Fill(Color),
    /// The window's material over `layer`, where glass may draw.
    Glass(GlassSurface, phux_design::Rgba8),
}

impl Ground {
    /// Glass over `layer` on a desktop; a phone's surfaces are opaque.
    pub(crate) fn glass(kind: GlassSurface, layer: phux_design::Rgba8, phone: bool) -> Self {
        if phone {
            Self::Fill(layer.paint())
        } else {
            Self::Glass(kind, layer)
        }
    }

    fn paint(self, e: El, t: &Tokens) -> El {
        match self {
            Self::Fill(fill) => e.fill(fill),
            Self::Glass(kind, layer) => t.glass_panel(e, kind, layer, layer),
        }
    }
}

/// How a surface's edge is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edging {
    /// The tier's own shadow ring, nothing drawn on the panel.
    Shadow,
    /// A uniform inside rim. Keep it steady as sheets scale in: a gradient
    /// on that moving edge flashes during the Settings entrance.
    Rim,
    /// An outside outline, for full-bleed content that reaches the
    /// panel's inside edge, without an element over its controls.
    Outline,
    /// Liquid glass's lit rim and sheen (`Tokens::glass_sheen`) on a
    /// glass ground; the matte rim where the ground draws opaque.
    Sheen,
}

/// A floating surface: lifted to `tier`, with its edge and corners.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Surface {
    tier: Tier,
    edge: Edging,
    radius: Option<f32>,
    ground: Option<Ground>,
}

impl Surface {
    /// A surface at `tier`, rimmed, its corners and fill the caller's.
    pub(crate) const fn new(tier: Tier) -> Self {
        Self {
            tier,
            edge: Edging::Rim,
            radius: None,
            ground: None,
        }
    }

    pub(crate) const fn edge(mut self, edge: Edging) -> Self {
        self.edge = edge;
        self
    }

    pub(crate) const fn radius(mut self, radius: f32) -> Self {
        self.radius = Some(radius);
        self
    }

    pub(crate) const fn ground(mut self, ground: Ground) -> Self {
        self.ground = Some(ground);
        self
    }

    /// The ground draws as glass here and now.
    fn glassy(&self, t: &Tokens) -> bool {
        matches!(self.ground, Some(Ground::Glass(kind, layer)) if t.glass(kind, layer).is_some())
    }

    /// `e` drawn as this surface: its corners, ground, edge, then lift.
    pub(crate) fn dress(self, e: El, t: &Tokens) -> El {
        let sheen = self.edge == Edging::Sheen && self.glassy(t);
        let e = match self.radius {
            Some(radius) => e.radius(radius),
            None => e,
        };
        let e = if t.touch() { e.continuous_corners() } else { e };
        let e = match self.ground {
            Some(ground) => ground.paint(e, t),
            None => e,
        };
        let (hairline, edge) = (t.space.hairline, t.roles.border.base.paint());
        if sheen {
            return t.elevate_panel(t.glass_sheen(e), self.tier);
        }
        match self.edge {
            Edging::Shadow => t.elevate(e, self.tier),
            Edging::Rim => t.elevate_panel(e.border(hairline, edge), self.tier),
            Edging::Sheen => t.elevate_panel(t.panel_rim(e), self.tier),
            Edging::Outline => t.elevate_panel(e.outline(hairline, 0.0, edge), self.tier),
        }
    }
}
