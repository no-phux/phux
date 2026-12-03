//! The app tile a row leads with: a small rounded square in the program's
//! own colour, as a dock or launcher draws an app, so a row reads as what
//! runs there before its words do. A bundled agent wears its brand, a
//! shell the terminal's dark face, another resource kind its own hue, and a
//! declared tool without a logo a palette colour from its name. Forced
//! colours drop every fill, leaving the glyph in the text colour on an
//! outline.

use phux_design::Rgb8;
use rune::Color;

use super::{Paint, Tokens};

/// A tile's face: what fills it and the ink its glyph takes. No fill under
/// forced colours, where the tile is an outline instead.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TileFace {
    pub(crate) fill: Option<Color>,
    pub(crate) ink: Color,
}

/// What a tile stands for, as the tile's colour knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TileKind<'a> {
    /// A bundled agent, by its declared slug.
    Tool(&'a str),
    /// A shell, or a terminal running something without a logo.
    Terminal,
    Document,
    Tree,
    Surface,
    /// An agent or resource phux cannot name.
    Other,
    /// A declared tool without a bundled logo, drawn as its initial.
    Monogram(&'a str),
}

const WHITE: Rgb8 = Rgb8::hex(0x00FF_FFFF);
const TERMINAL: (Rgb8, Rgb8) = (Rgb8::hex(0x002E_3036), Rgb8::hex(0x00E6_E8EB));
const OTHER: (Rgb8, Rgb8) = (Rgb8::hex(0x005C_6370), WHITE);

/// The fill and glyph ink of a bundled agent's tile.
fn brand(slug: &str) -> Option<(Rgb8, Rgb8)> {
    Some(match slug {
        "claude" => (Rgb8::hex(0x00D9_7757), WHITE),
        "codex" => (Rgb8::hex(0x00F2_F2F2), Rgb8::hex(0x0011_1111)),
        "opencode" => (Rgb8::hex(0x0048_4A50), WHITE),
        _ => return None,
    })
}

fn colors(kind: TileKind<'_>) -> (Rgb8, Rgb8) {
    match kind {
        TileKind::Tool(slug) => brand(slug).unwrap_or(OTHER),
        TileKind::Terminal => TERMINAL,
        TileKind::Document => (Rgb8::hex(0x003B_76E1), WHITE),
        TileKind::Tree => (Rgb8::hex(0x007E_57C2), WHITE),
        TileKind::Surface => (Rgb8::hex(0x0026_8F6A), WHITE),
        TileKind::Other => OTHER,
        TileKind::Monogram(slug) => {
            let fill = phux_config_core::host_color::PALETTE
                [phux_config_core::host_color::auto_index(slug)]
            .1;
            let fill = Rgb8::hex(fill);
            let ink = crate::theme::on_fill(fill.opaque().paint());
            let ink = if ink == Color::WHITE {
                WHITE
            } else {
                Rgb8::hex(0x0011_1111)
            };
            (fill, ink)
        }
    }
}

/// The tile for `kind` as these tokens draw it.
pub(crate) fn tile_face(kind: TileKind<'_>, t: &Tokens) -> TileFace {
    if t.forced {
        return TileFace {
            fill: None,
            ink: t.roles.text.text.paint(),
        };
    }
    let (fill, ink) = colors(kind);
    TileFace {
        fill: Some(fill.opaque().paint()),
        ink: ink.opaque().paint(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glyph_reads_on_its_own_tile() {
        let kinds = [
            TileKind::Tool("claude"),
            TileKind::Tool("codex"),
            TileKind::Tool("opencode"),
            TileKind::Terminal,
            TileKind::Document,
            TileKind::Tree,
            TileKind::Surface,
            TileKind::Other,
            TileKind::Monogram("aider"),
            TileKind::Monogram("goose"),
        ];
        for kind in kinds {
            let (fill, ink) = colors(kind);
            let ratio = crate::theme::contrast(fill.opaque().paint(), ink.opaque().paint());
            assert!(ratio >= 3.0, "{kind:?}: {ratio}");
        }
    }
}
