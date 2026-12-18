//! The one field frame: Rune's native editor (native input finds a field
//! by its key, so the editor keeps its own) in a kit `TextInput`'s look.

use rune::{Color, El, TextStyle, row};

use crate::ui::tokens::{Paint, Tokens};

/// A field's frame: the control outline at `radius.sm`, on `fill` or
/// none. A `touch` field is a whole 44-point target, its line centred
/// by [`centred_line`]; a pointer one is a row tall.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Field {
    pub(crate) fill: Option<Color>,
    pub(crate) touch: bool,
    /// Off, the outline steps back to the muted border, as the kit's
    /// disabled field does.
    pub(crate) enabled: bool,
}

impl Field {
    /// The frame, ready for what leads it, the editor, and what trails it,
    /// in that order.
    pub(crate) fn shell(self, t: &Tokens) -> El {
        let s = &t.space;
        let edge = if self.enabled {
            t.roles.border.control
        } else {
            t.roles.border.muted
        };
        let shell = row()
            .w_full()
            .min_w(0.0)
            .px(s.s2)
            .gap(s.s2)
            .radius(t.radius.sm)
            .items_center()
            .border(s.hairline, edge.paint());
        let shell = if self.touch {
            shell.min_h(s.touch_min)
        } else {
            shell.min_h(s.row_h).py(s.s1)
        };
        let shell = if t.touch() {
            shell.continuous_corners()
        } else {
            shell
        };
        let shell = match self.fill {
            Some(fill) => shell.fill(fill),
            None => shell,
        };
        if self.enabled { t.well(shell) } else { shell }
    }

    /// `input` fitted to this frame: on a touch field its `font` line is
    /// centred in the whole target, so the target is all field.
    pub(crate) fn fit(self, input: El, font: TextStyle, t: &Tokens) -> El {
        if self.touch {
            centred_line(input, font, t.space.touch_min)
        } else {
            input
        }
    }
}

/// `input`'s one line of `font` centred in a target at least `least`
/// tall. A native field lays its line out from its top inset, not from
/// the row's alignment, so the inset is what centres it: equal room
/// above and below, at every text size.
pub(crate) fn centred_line(input: El, font: TextStyle, least: f32) -> El {
    let line = font.line_px();
    let height = least.max(line);
    input.min_h(height).py((height - line) / 2.0).min_w(0.0)
}
