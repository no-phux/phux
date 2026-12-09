//! A phone pane just opened, while the size it asked for makes its round
//! trip (`desk/phone/refit.rs`): its ground, not the old grid clipped, so
//! the first text seen is already the phone's width; that text then fades
//! in ([`fade_in`]).

use phux_client_runtime::publication::GridFrame;
use phux_protocol::ids::ResourceId;
use rune::El;

use super::{Lit, Tokens, framed, headed, keyed, terminal_input};
use crate::desk::Desk;
use crate::grid;

pub(super) fn pane(
    desk: &Desk,
    id: &ResourceId,
    (several, focused, lit): (bool, bool, Lit),
    host: El,
    frame: &GridFrame,
    t: &Tokens,
) -> El {
    let ground = grid::background(frame);
    // Touches still reach it: a swipe begun now must not be lost.
    let host = terminal_input(host.fill(ground), desk, id);
    let held = headed(desk, id, several, focused, host, t);
    keyed(desk, id, framed(desk, id, held, ground, lit, t), t)
}

/// The grid of a pane held until now: it fades in onto the ground it was
/// held on, rather than popping onto it.
pub(super) fn fade_in(desk: &Desk, id: &ResourceId, layer: El, t: &Tokens) -> El {
    if desk.phone_brightens(id) {
        layer.transition(super::super::motion::fade_on(t.motion.select, t))
    } else {
        layer
    }
}
