//! What a screen reader calls a pane: its title, the state its mark tells,
//! and where it sits among a split's panes (`api, needs you, pane 2 of 4`).
//! The pane's card carries the name, and its terminal is named by the card
//! (`grid::Reader`), so a title that changes never rebuilds the grid.

use phux_protocol::ids::ResourceId;
use rune::{Current, El};

use super::Tokens;
use crate::desk::Desk;
use crate::ui::state_marks::spoken;

/// `id`'s name, as its card says it.
pub(super) fn name(desk: &Desk, id: &ResourceId, t: &Tokens) -> String {
    let title = desk
        .addressable_of(id)
        .map_or_else(|| desk.unnamed_pane(id), |a| a.presentation(desk).name);
    spoken(&title, desk.activities.mark(id), t)
}

/// `card` as `id`'s named group, the current one while it has the keyboard.
pub(super) fn named(desk: &Desk, id: &ResourceId, card: El, t: &Tokens) -> El {
    let card = card.role("group").label(name(desk, id, t));
    if desk.keyboard().is_some_and(|(has, _)| has == id) {
        card.current(Current::True)
    } else {
        card
    }
}
