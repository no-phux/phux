//! A phone pane just opened, while the size it asked for makes its round
//! trip (`desk/phone/refit.rs`): the grid it has, clipped to the stage and
//! dimmed, so the pane is never bare ground; then, the grid at its own
//! size landed, brightening into it. Built as the live pane is, element
//! for element, so the brightening grid is the one that stays.

use phux_client_runtime::publication::GridFrame;
use phux_protocol::ids::ResourceId;
use rune::El;

use super::{Lit, Tokens, framed, headed, keyed, terminal_input, terminal_layer};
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
    let pad = super::terminal_padding(desk);
    let padding = grid::padding(
        frame,
        &desk.metrics(),
        desk.grid_ink(t),
        desk.settings.terminal.padding,
        pad,
    );
    // Dimmed to the trough a working mark breathes down to: there, and
    // plainly not yet live. It fades in where it first shows, and its own
    // opacity carries it up to whole once its size lands.
    let shade = if desk.phone_brightens(id) {
        1.0
    } else {
        t.motion.pulse.min_opacity
    };
    let layer = terminal_layer(desk, id, frame, focused, false, t)
        .opacity(shade)
        .opacity_motion(t.motion.select.enter)
        // The grid at its own size replaces the other in place, clipped:
        // its box takes the new size at once rather than springing to it.
        .frame_motion(rune::Anim::INSTANT);
    // Touches still reach it: a swipe begun now must not be lost.
    let host = terminal_input(host.fill(ground), desk, id)
        .child(padding)
        .child(layer);
    let host = grid::beneath_reader(host, frame, &desk.metrics(), desk.grid_reader(), pad);
    let held = headed(desk, id, several, focused, host, t);
    // It fades in where it stands, not growing in: the grid in it is about
    // to change size, which a growing card would spring through.
    keyed(desk, id, framed(desk, id, held, ground, lit, t), t)
        .transition(super::super::motion::fade_on(t.motion.select, t))
}
