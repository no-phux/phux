//! What a row says beyond its name and place: a pane on its way, one that
//! never came (both in its tile's place), and how much room its words get.

use rune::{Color, El, text};

use super::super::super::state_marks::{dot_size, face};
use super::super::super::{Paint, Tokens, element_keys, motion};
use super::{Row, STATE_WORD, place};
use crate::activity::Mark;
use crate::desk::Desk;
use crate::ui::tokens::Voice;

impl Row<'_> {
    /// The place, cut by whole components to `room` points of `font`.
    pub(super) fn fitted(&self, room: f32, font: rune::TextStyle) -> Option<String> {
        let at = self.place.as_deref()?;
        if self.plain {
            return Some(at.to_owned());
        }
        place::fitted(at, room, font, self.session)
    }

    /// The room a split's place has on its own line, beside what needs
    /// you and the pane count.
    pub(super) fn beside(&self, t: &Tokens) -> f32 {
        let word = self.attention(t).map_or(0.0, |_| {
            let said = super::doing(None, self.mark, t).map(|(word, _)| word);
            place::name_width(&said.unwrap_or_default(), t.ty.caption) + t.space.s2
        });
        f32::from(self.room) - chrome() - t.space.s4 - t.space.s2 - word
    }

    /// The room a merged single row's place has after its session name and tools.
    pub(super) fn session_line_room(&self, session: &super::super::Header<'_>, t: &Tokens) -> f32 {
        let font = super::super::Heading::Session.font(t);
        let marks = u8::from(session.host.is_some())
            + u8::from(session.color.is_some())
            + u8::from(session.branch);
        let leading = f32::from(marks) * (t.icon.size.sm + t.space.s1);
        let name = leading + place::name_width(session.name, font);
        f32::from(self.room) - chrome() - session_tools_width(session, t) - name - t.space.s1
    }

    /// Whether the attention word fits whole beside the session's least hit width.
    pub(super) fn session_attention_fits(
        &self,
        session: &super::super::Header<'_>,
        t: &Tokens,
    ) -> bool {
        let word = super::doing(None, self.mark, t).map_or_default(|(w, _)| w);
        let need = t.space.pointer_min + t.space.s1 + place::width(&word, t.ty.caption.medium());
        f32::from(self.room) - chrome() - session_tools_width(session, t) >= need
    }

    /// `Pane` says nothing of where: it sits back further than a path.
    pub(super) fn place_ink(&self, quiet: Color, t: &Tokens) -> Color {
        if self.plain {
            t.roles.text.faint.paint()
        } else {
            quiet
        }
    }

    /// Attention earns a word in the row, in its state's tone. The tile's
    /// badge already shows routine states, and every state is named in the
    /// row's description.
    pub(super) fn attention(&self, t: &Tokens) -> Option<El> {
        self.attention_el(false, t)
    }

    pub(super) fn attention_el(&self, truncate: bool, t: &Tokens) -> Option<El> {
        if !self.mark.needs_you() || self.mark == Mark::Done {
            return None;
        }
        let f = face(self.mark, t);
        f.word.map(|word| {
            let word = text(word)
                .key(STATE_WORD)
                .font(t.ty.caption.medium())
                .color(f.ink)
                .a11y_hidden();
            let word = if truncate {
                word.min_w(0.0).truncate()
            } else {
                word
            };
            motion::turn(word, t)
        })
    }

    /// What leads a row: its tile, or in the tile's place (as a browser's
    /// tab trades its icon for a spinner) a pane on its way, or one that
    /// never came, its whole story in the tooltip. The two take turns in
    /// one box, so nothing beside them moves.
    pub(super) fn lead(&self, ground: Color, t: &Tokens) -> El {
        let reach = if self.panes > 1 {
            t.space.s1
        } else {
            t.space.s0
        };
        let size = t.space.s5 + reach;
        let shown = self
            .status(t)
            .unwrap_or_else(|| rune::el().key("row-tile").child(self.identity(ground, t)));
        // Output nobody has seen: a quiet dot at the tile's corner, where a
        // louder mark would wear its badge.
        let dot = dot_size(t);
        let unread = self.unread.then(|| {
            (rune::el()
                .key("row-unread")
                .size(dot, dot)
                .radius(dot / 2.0))
            .pin(None, None, Some(t.space.s0), Some(t.space.s0))
            .inert()
            .fill(t.roles.text.dim.paint())
            .border(t.space.hairline, ground)
            .a11y_hidden()
        });
        motion::turns(
            rune::el()
                .key("row-lead")
                .size(size, size)
                .center()
                .child(motion::turn(shown, t))
                .children(unread),
        )
    }

    fn status(&self, t: &Tokens) -> Option<El> {
        match self.arrival {
            Arrival::Here => None,
            Arrival::Failed => Some(
                rune::icon(&super::super::super::icons::STATUS_FAILED, t.icon.size.sm)
                    .key("row-failed")
                    .color(t.roles.status.failed.paint())
                    .help("That pane didn't load. Press the row to try again."),
            ),
            Arrival::Opening => Some(
                crate::ui::delay::indicator(t.icon.size.sm, t.roles.text.dim.paint(), t)
                    .key("row-opening")
                    .label("Opening"),
            ),
        }
    }
}

/// What a row's tile gives its place to, for a switch to the row.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(in crate::ui::sidebar) enum Arrival {
    /// Nothing: the tile.
    Here,
    /// Its pane is on its way to the screen and taking long enough to say so.
    Opening,
    /// Its pane was asked for and never arrived.
    Failed,
}

impl Arrival {
    pub(super) const fn of(failed: bool, opening: bool) -> Self {
        if failed {
            Self::Failed
        } else if opening {
            Self::Opening
        } else {
            Self::Here
        }
    }
}

/// The sidebar's width in whole points, as a row's memo can hash it.
pub(super) fn room(desk: &Desk) -> u16 {
    crate::num::sat_u16(desk.sidebar_width())
}

/// The width `session_tools` and its gap take on a merged row's session line.
fn session_tools_width(session: &super::super::Header<'_>, t: &Tokens) -> f32 {
    let buttons = if session.key.is_some() {
        t.space.pointer_min + t.space.pointer_min
    } else {
        0.0
    };
    let count = if session.indicators && session.pane_count > 0 {
        place::width(&session.pane_count.to_string(), t.ty.caption.figures()) + t.space.s1
    } else {
        0.0
    };
    let tools = buttons + count;
    if tools > 0.0 { tools + t.space.s1 } else { 0.0 }
}

/// What a row's own chrome takes from the sidebar's width before its words
/// ([`crate::ui::tokens::layout::SidebarRow::chrome`]).
pub(super) const fn chrome() -> f32 {
    crate::ui::tokens::layout::SIDEBAR_ROW.chrome
}

/// The selection pill's group for this frame ([`Desk::selection_parity`]).
pub(in crate::ui::sidebar) const fn selection_group(desk: &Desk) -> &'static str {
    if desk.selection_parity() {
        SELECTION_ACROSS
    } else {
        element_keys::SIDEBAR_SELECTION
    }
}

/// The selection's other group: a pill of one group never slides into the
/// other, so crossing sessions fades the pill out and in at its new row.
const SELECTION_ACROSS: &str = "sidebar-selection-across";
