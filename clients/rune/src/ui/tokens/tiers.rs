//! Elevation in Rune is matte: a fine edge, a contact shadow and a softer
//! shadow where a surface actually floats over other content.

use std::hash::{Hash, Hasher};

use phux_design::Roles;
use phux_design::tokens as tok;
use rune::{Color, Shadow};

use super::Paint;

/// Where a surface sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Tier {
    /// Low surfaces such as banners and neutral buttons.
    Raised,
    /// Find bar, toasts and the ask card.
    Floating,
    /// Menus, popovers, the palette, sheets, the inbox.
    Overlay,
}

/// The shadow stacks for one mode, ready to paint.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Tiers {
    pub(crate) raised: Vec<Shadow>,
    pub(crate) floating: Vec<Shadow>,
    pub(crate) overlay: Vec<Shadow>,
}

fn layer(s: &tok::Shadow, ring: Color) -> Shadow {
    let color = match s.kind {
        "ring" => ring,
        _ => {
            let c = s.color.paint();
            Color { a: s.alpha, ..c }
        }
    };
    Shadow {
        x: s.x,
        y: s.y,
        blur: s.blur,
        spread: s.spread,
        color,
        inset: false,
    }
}

impl Tiers {
    pub(crate) fn new(roles: &Roles) -> Self {
        let e = if roles.mode.is_dark() {
            tok::ELEVATION.dark
        } else {
            tok::ELEVATION.light
        };
        let ring = roles.border.base.paint();
        let stack = |t: &[tok::Shadow], max| {
            t.iter()
                .filter(|s| s.kind != "lit")
                .take(max)
                .map(|s| layer(s, ring))
                .collect()
        };
        Self {
            raised: stack(e.raised, 2),
            floating: stack(e.floating, 3),
            overlay: stack(e.overlay, 3),
        }
    }

    pub(crate) fn of(&self, tier: Tier) -> &[Shadow] {
        match tier {
            Tier::Raised => &self.raised,
            Tier::Floating => &self.floating,
            Tier::Overlay => &self.overlay,
        }
    }

    /// The first drop's colour: what a legacy `shade` was.
    pub(crate) fn drop_color(&self, tier: Tier) -> Color {
        (self.of(tier).iter())
            .find(|s| !s.inset && s.blur > 0.0)
            .map_or(Color::TRANSPARENT, |s| s.color)
    }

    pub(crate) fn hash_into(&self, h: &mut impl Hasher) {
        for stack in [&self.raised, &self.floating, &self.overlay] {
            for s in stack {
                [s.x, s.y, s.blur, s.spread].map(f32::to_bits).hash(h);
                (s.color, s.inset).hash(h);
            }
            stack.len().hash(h);
        }
    }
}
