//! Vendored 1-bit bitmap font and procedural glyph coverage.
//!
//! A 1-bit font (not an antialiasing rasterizer) is load-bearing:
//! every pixel is the cell's fg or bg, so rendering adds no colours and GIF
//! palettes stay exact. The accepted cost is narrow coverage; CJK and emoji
//! render as tofu.
//!
//! [`boxdraw`] draws box/block glyphs before the face and a small set of
//! missing symbols after it.

pub(crate) mod boxdraw;

/// Spleen 2.1.0 (BSD-2-Clause; its notice is in `/THIRD-PARTY-NOTICES.md`),
/// chosen for its box drawing and Powerline coverage. Every glyph is 8x16.
const HEX: &str = include_str!("../../assets/spleen-8x16.hex");
// Four hex digits, a colon, sixteen hex bytes and LF.
const GLYPHS: usize = HEX.len() / 38;

/// A monospaced 1-bit bitmap face: glyphs sorted by codepoint, one byte per
/// pixel row, MSB leftmost.
#[derive(Debug)]
pub(crate) struct BitmapFont {
    pub(crate) cell_w: u32,
    pub(crate) cell_h: u32,
    glyphs: [(u32, [u8; 16]); GLYPHS],
}

impl BitmapFont {
    /// The bitmap for `ch`, or `None` when the face has no glyph for it.
    pub(crate) fn glyph(&self, ch: char) -> Option<&[u8; 16]> {
        let index = self
            .glyphs
            .binary_search_by_key(&(ch as u32), |(code, _)| *code)
            .ok()?;
        Some(&self.glyphs[index].1)
    }
}

/// Decode once at compile time. A malformed or unsorted face must fail the build.
pub(crate) static SPLEEN_8X16: BitmapFont = {
    let mut glyphs = [(0, [0; 16]); GLYPHS];
    let mut rest = HEX;
    let mut i = 0;
    while !rest.is_empty() {
        let (code, tail) = rest.split_at(4);
        let (colon, tail) = tail.split_at(1);
        let (pixels, tail) = tail.split_at(32);
        let (newline, tail) = tail.split_at(1);
        assert!(colon.as_bytes()[0] == b':' && newline.as_bytes()[0] == b'\n');
        let (Ok(code), Ok(rows)) = (
            u32::from_str_radix(code, 16),
            u128::from_str_radix(pixels, 16),
        ) else {
            unreachable!();
        };
        assert!(i == 0 || glyphs[i - 1].0 < code);
        glyphs[i] = (code, rows.to_be_bytes());
        rest = tail;
        i += 1;
    }
    BitmapFont {
        cell_w: 8,
        cell_h: 16,
        glyphs,
    }
};

/// Synthesize bold by OR-ing a pixel row with itself shifted one column.
/// Bold changes weight only, never colour, matching libghostty.
pub(crate) const fn bold_row(row: u8) -> u8 {
    row | (row >> 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_glyphs_are_exactly_what_the_face_lacks() {
        // A face upgrade that gains one of these must fail here rather than
        // silently prefer a hand-drawn approximation of a real glyph.
        for ch in (0..=0xffff_u32).filter_map(char::from_u32) {
            if boxdraw::covers_fallback(ch) {
                assert!(
                    SPLEEN_8X16.glyph(ch).is_none(),
                    "U+{:04X} is in the face; drop it from the fallback tier",
                    ch as u32
                );
            }
        }
    }

    #[test]
    fn the_face_matches_the_published_cell_size() {
        assert_eq!(SPLEEN_8X16.cell_w, crate::FACE_CELL_WIDTH_PX);
        assert_eq!(SPLEEN_8X16.cell_h, crate::FACE_CELL_HEIGHT_PX);
    }

    #[test]
    fn every_glyph_is_one_full_cell() {
        assert_eq!(GLYPHS, 969 + 146, "encoded cells plus small-gap blanks");
        assert!(HEX.lines().all(|line| line.len() == 4 + 1 + 2 * 16));
        // A small gap is intentionally blank; a larger gap renders as tofu.
        assert_eq!(SPLEEN_8X16.glyph('\u{01e4}'), Some(&[0; 16]));
        assert_eq!(SPLEEN_8X16.glyph('\u{02e0}'), None);
        assert_eq!(
            SPLEEN_8X16.glyph('A'),
            Some(&[
                0x00, 0x00, 0x7c, 0xc6, 0xc6, 0xc6, 0xfe, 0xc6, 0xc6, 0xc6, 0xc6, 0xc6, 0x00, 0x00,
                0x00, 0x00
            ])
        );
    }
}
