//! The one surface recipe: what a floating panel stands on, its edge,
//! its corners and its lift, drawn in one order. Each family of floating
//! surface names its preset (`Surface::menu`, `dialog`, `bar`, `drawer`,
//! `bottom_sheet`, `page`), so its members share one tier, radius,
//! material and edge; the builder stays for a surface no family fits.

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
    corners: Option<[f32; 4]>,
    ground: Option<Ground>,
}

impl Surface {
    /// A surface at `tier`, rimmed, its corners and fill the caller's.
    pub(crate) const fn new(tier: Tier) -> Self {
        Self {
            tier,
            edge: Edging::Rim,
            corners: None,
            ground: None,
        }
    }

    /// A menu, standing beside what it acts on: the palette, the phone's
    /// long-press menu, its pane picker. Overlay glass at the large
    /// radius, lit by the sheen; on a phone the raised grouped card at
    /// the extra-large radius, its own shadow its edge.
    pub(crate) fn menu(t: &Tokens, phone: bool) -> Self {
        if phone {
            return Self::new(Tier::Overlay)
                .radius(t.radius.xl)
                .ground(Ground::Fill(t.roles.layer.raised.paint()))
                .edge(Edging::Shadow);
        }
        Self::new(Tier::Overlay)
            .radius(t.radius.lg)
            .ground(Ground::Glass(GlassSurface::Overlay, t.roles.layer.overlay))
            .edge(Edging::Sheen)
    }

    /// A dialog over the scrim: a sheet, the confirm card, an extension's
    /// prompt, a popup. Overlay glass (opaque on a phone) at the large
    /// radius with a steady rim, which stays still as the panel scales in
    /// where a gradient edge would flash.
    pub(crate) fn dialog(t: &Tokens, phone: bool) -> Self {
        Self::new(Tier::Overlay)
            .radius(t.radius.lg)
            .ground(Ground::glass(
                GlassSurface::Overlay,
                t.roles.layer.overlay,
                phone,
            ))
            .edge(Edging::Rim)
    }

    /// A bar floating over the terminal: find, which-key, the way back to
    /// live, a question's bar. Floating glass (opaque on a phone) at the
    /// large radius, lit by the sheen.
    pub(crate) fn bar(t: &Tokens, phone: bool) -> Self {
        Self::new(Tier::Floating)
            .radius(t.radius.lg)
            .ground(Ground::glass(
                GlassSurface::Floating,
                t.roles.layer.overlay,
                phone,
            ))
            .edge(Edging::Sheen)
    }

    /// A drawer sliding in from the window's edge, which it reaches top
    /// to bottom, so square: overlay glass over the raised layer, rimmed.
    pub(crate) fn drawer(t: &Tokens) -> Self {
        Self::new(Tier::Overlay)
            .ground(Ground::glass(
                GlassSurface::Overlay,
                t.roles.layer.raised,
                false,
            ))
            .edge(Edging::Rim)
    }

    /// A phone sheet resting on the bottom edge: the raised card, its top
    /// corners extra-large, its own shadow its edge.
    pub(crate) fn bottom_sheet(t: &Tokens) -> Self {
        let r = t.radius.xl;
        Self::new(Tier::Overlay)
            .top_radius(r)
            .ground(Ground::Fill(t.roles.layer.raised.paint()))
            .edge(Edging::Shadow)
    }

    /// A phone sheet that fills the page: the page's own ground, which
    /// its grouped cards are raised from, square, its shadow its edge.
    pub(crate) fn page(t: &Tokens) -> Self {
        Self::new(Tier::Overlay)
            .ground(Ground::Fill(t.roles.layer.ground.paint()))
            .edge(Edging::Shadow)
    }

    pub(crate) const fn edge(mut self, edge: Edging) -> Self {
        self.edge = edge;
        self
    }

    pub(crate) const fn radius(mut self, radius: f32) -> Self {
        self.corners = Some([radius; 4]);
        self
    }

    /// Round only the top corners, for a panel resting on an edge.
    pub(crate) const fn top_radius(mut self, radius: f32) -> Self {
        self.corners = Some([radius, radius, 0.0, 0.0]);
        self
    }

    /// Leave the corners the content's own: a button's or a chip's.
    pub(crate) const fn own_corners(mut self) -> Self {
        self.corners = None;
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
        let e = match self.corners {
            Some(corners) => e.corners(corners),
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
