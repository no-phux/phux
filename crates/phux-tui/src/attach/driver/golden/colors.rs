//! The colours panes are drawn in. The live client writes a palette colour as
//! the RGB it stands for: what the program set it to, else the engine's own
//! palette. A default colour stays the terminal's own.

use std::collections::HashMap;

use super::*;
use crate::attach::pane_state::{AttachKernel, published_replica};
use crate::layout::Rect;

pub(super) const PANES: [&[u8]; 3] = [
    // The sixteen, as text, bold text and ground; then the 256, a line under
    // text in a colour of its own, and reversed ones.
    b"\x1b[30ma\x1b[31mb\x1b[32mc\x1b[33md\x1b[34me\x1b[35mf\x1b[36mg\x1b[37mh\x1b[90mi\x1b[91mj\x1b[92mk\x1b[93ml\x1b[94mm\x1b[95mn\x1b[96mo\x1b[97mp\x1b[0m\r\n\
      \x1b[1;30ma\x1b[31mb\x1b[32mc\x1b[33md\x1b[34me\x1b[35mf\x1b[36mg\x1b[37mh\x1b[90mi\x1b[97mp\x1b[0m\r\n\
      \x1b[40ma\x1b[41mb\x1b[42mc\x1b[43md\x1b[44me\x1b[45mf\x1b[46mg\x1b[47mh\x1b[100mi\x1b[101mj\x1b[107mp\x1b[0m\r\n\
      \x1b[38;5;1ma\x1b[38;5;16mb\x1b[38;5;21mc\x1b[38;5;67md\x1b[38;5;208me\x1b[38;5;231mf\x1b[38;5;232mg\x1b[38;5;255mh\x1b[48;5;130mi\x1b[0m\r\n\
      \x1b[4;58;5;1mline\x1b[0m \x1b[7;31mflip\x1b[0m \x1b[7;38;5;30;42mboth\x1b[0m",
    // Its own palette: 1 and 208 stay set, 2 is set and given back. Its own
    // default colours are not drawn.
    b"\x1b]4;1;#102030;208;#405060\x07\x1b]4;2;#ffffff\x07\x1b]104;2\x07\x1b]10;#aabbcc\x07\x1b]11;#223344\x07\
      plain \x1b[31mone \x1b[32mtwo \x1b[38;5;208mfar \x1b[41mbed\x1b[0m\r\n\x1b[41m\x1b[K",
    // All of it given back.
    b"\x1b]4;1;#102030;208;#405060\x07\x1b]104\x07\x1b[31mone \x1b[38;5;208mfar",
];

pub(super) fn scenes() -> Vec<Scene> {
    let colors = Scene {
        name: "colors",
        over: Over::Colors,
        third: true,
        ..PLAIN
    };
    vec![
        // A terminal of 16 colours gets the same panes.
        Scene {
            name: "colors_16",
            depth: Depth::Ansi16,
            ..colors
        },
        colors,
    ]
}

/// Gives every pane the colours the live renderer writes: a composed frame
/// keeps the palette's numbers.
pub(super) fn ink(
    frame: &mut RenderedFrame,
    kernel: &AttachKernel,
    panes: &mut HashMap<ResourceId, PaneSlot>,
    rects: &HashMap<ResourceId, Rect>,
) -> Outcome<()> {
    for (id, slot) in panes {
        let Some(rect) = rects.get(id) else { continue };
        let walk = published_replica(kernel, id).ok_or("no replica")?;
        let mut bytes = Vec::new();
        slot.renderer
            .render_at_full(walk, &mut bytes, (rect.x, rect.y), (rect.w, rect.h))?;
        let shown = marks::replay(&bytes, (frame.cols, frame.rows))?;
        for y in rect.y..rect.y + rect.h {
            for x in rect.x..rect.x + rect.w {
                if let (Some(to), Some(cell)) = (frame.cell_mut(y, x), shown.cell(y, x)) {
                    to.style.fg = cell.style.fg;
                    to.style.bg = cell.style.bg;
                }
            }
        }
    }
    Ok(())
}
