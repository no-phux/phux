//! The one surface recipe: what a floating panel stands on, its edge,
//! its corners and its lift, drawn in one order. Each family of floating
//! surface names its preset (`Surface::menu`, `dialog`, `bar`, `drawer`,
//! `bottom_sheet`, `page`), so its members share one tier, radius,
//! material and edge; the builder stays for a surface no family fits.

use rune::{Color, El};

use crate::ui::tokens::{Paint, Tier, Tokens};

/// How a surface's edge is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edging {
    /// The tier's own shadow ring, nothing drawn on the panel.
    Shadow,
    /// A uniform inside rim. Keep it steady as sheets scale in: a gradient
    /// on that moving edge flashes during the Settings entrance.
    Rim,
    /// The matte rim ([`Tokens::panel_rim`]).
    Matte,
}

/// A floating surface: lifted to `tier`, with its edge and corners.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Surface {
    tier: Tier,
    edge: Edging,
    corners: Option<[f32; 4]>,
    ground: Option<Color>,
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
    /// long-press menu, its pane picker. The raised grouped card at
    /// the extra-large radius, its own shadow its edge.
    pub(crate) fn menu(t: &Tokens) -> Self {
        Self::new(Tier::Overlay)
            .radius(t.radius.xl)
            .ground(t.roles.layer.raised.paint())
            .edge(Edging::Shadow)
    }

    /// A dialog over the scrim: a sheet, the confirm card, an extension's
    /// prompt, a popup. Opaque at the large radius with a steady rim, which
    /// stays still as the panel scales in where a gradient edge would flash.
    pub(crate) fn dialog(t: &Tokens) -> Self {
        Self::new(Tier::Overlay)
            .radius(t.radius.lg)
            .ground(t.roles.layer.overlay.paint())
            .edge(Edging::Rim)
    }

    /// A bar floating over the terminal: find, which-key, the way back to
    /// live, a question's bar. Opaque at the large radius.
    pub(crate) fn bar(t: &Tokens) -> Self {
        Self::new(Tier::Floating)
            .radius(t.radius.lg)
            .ground(t.roles.layer.overlay.paint())
            .edge(Edging::Matte)
    }

    /// A phone sheet resting on the bottom edge: the raised card, its top
    /// corners extra-large, its own shadow its edge.
    pub(crate) fn bottom_sheet(t: &Tokens) -> Self {
        let r = t.radius.xl;
        Self::new(Tier::Overlay)
            .top_radius(r)
            .ground(t.roles.layer.raised.paint())
            .edge(Edging::Shadow)
    }

    /// A phone sheet that fills the page: the page's own ground, which
    /// its grouped cards are raised from, square, its shadow its edge.
    pub(crate) fn page(t: &Tokens) -> Self {
        Self::new(Tier::Overlay)
            .ground(t.roles.layer.ground.paint())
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

    pub(crate) const fn ground(mut self, ground: Color) -> Self {
        self.ground = Some(ground);
        self
    }

    /// `e` drawn as this surface: its corners, ground, edge, then lift.
    pub(crate) fn dress(self, e: El, t: &Tokens) -> El {
        let e = match self.corners {
            Some(corners) => e.corners(corners),
            None => e,
        };
        let e = e.continuous_corners();
        let e = match self.ground {
            Some(ground) => e.fill(ground),
            None => e,
        };
        let (hairline, edge) = (t.space.hairline, t.roles.border.base.paint());

        match self.edge {
            Edging::Shadow => t.elevate(e, self.tier),
            Edging::Rim => t.elevate_panel(e.border(hairline, edge), self.tier),
            Edging::Matte => t.elevate_panel(t.panel_rim(e), self.tier),
        }
    }
}
