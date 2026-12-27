//! The terminal area: the split tree, a neutral edge around the focused
//! pane, and draggable gutters. A lone pane goes flush.

use std::time::Instant;

use phux_client_core::layout::LayoutNode;
use phux_protocol::ids::ResourceId;
use rune::{Color, Cx, El, col, el};

use super::status::placeholder;
use super::{Paint, Tokens, overlay, terminal_padding};
use crate::desk::Desk;
use crate::{grid, perf};

mod card;
mod held;
mod input;
mod name;
use card::{keyed, phone_document_card};
use input::terminal_input;

pub(super) fn view(desk: &Desk, ink: &Tokens, cx: &Cx<Desk>) -> El {
    let t = ink;
    desk.scale.set(cx.env().scale);
    desk.ease_on(super::motion::wheel(t));
    desk.connection.painted.replace(None);
    let area = el()
        .key("terminal")
        .grow(1.0)
        .w_full()
        .min_h(0.0)
        .min_w(0.0);
    let waiting = || {
        el().w_full()
            .h_full()
            .center()
            .child(placeholder(desk, ink))
    };
    // The stage's own wait is one element over whatever is under it, so
    // the panes arriving under it never move or remount it.
    let wait = || super::status::stage_wait(desk, t);
    let held = desk.link.stage.held.as_ref();
    // The last connection's picture stands in until this one's own lands.
    let layout = desk.connection.layout.as_ref();
    // A switch's held picture stands in as it was laid out, over the new
    // host's layout until that one has drawn every pane.
    let switching = desk.held_switch();
    let tree = (switching.map(|held| &held.layout)).or(layout);
    if tree.or_else(|| held.map(|held| &held.layout)).is_none() {
        return phone_wait(area).child(waiting()).children(wait());
    }
    let Some(phone) = &desk.phone else {
        return area;
    };
    phone_stage(desk, phone, area, t, waiting).children(wait())
}

/// The phone shows one pane at a time. A previous host's picture is inert.
fn phone_stage(
    desk: &Desk,
    phone: &crate::desk::phone::Phone,
    area: El,
    t: &Tokens,
    waiting: impl FnOnce() -> El,
) -> El {
    let shown = desk.connection.shown.is_some() && desk.connection.layout.is_some();
    let held = desk.link.stage.held.as_ref();
    let area = match held.filter(|_| !shown || desk.held_switch().is_some()) {
        Some(held) => area.child(pane(desk, &held.focus, t).inert()),
        None if !shown => return phone_wait(area).child(waiting()),
        None => super::spatial::view(desk, phone, t, area),
    };
    let area = super::motion::dimmed(area, &desk.link.stage.picture, t.motion.control, t);
    revealed(area, desk, t)
}

/// A phone's stage while no pane is shown measures the room its first one
/// fills, so that pane's size can go out with the session's attach.
fn phone_wait(area: El) -> El {
    area.on_layout(|d: &mut Desk, r| d.phone_stage_laid_out([r[2], r[3]]))
}

/// The first picture after a wait, fading in over the ground.
fn revealed(e: El, desk: &Desk, t: &Tokens) -> El {
    match &desk.link.stage.reveal {
        Some((_, fade)) => super::motion::faded(e, fade, t.motion.press, t),
        None => e,
    }
}

/// A pane: what a feature draws (`features::pane`), a document mirror, or
/// a terminal.
pub(super) fn pane(desk: &Desk, id: &ResourceId, ink: &Tokens) -> El {
    if let Some(content) = crate::features::pane(desk, id, ink) {
        return keyed(desk, id, phone_document_card(content, ink), ink);
    }
    if desk.is_document(id) {
        let content = super::documents::view(desk, id, ink);
        return keyed(desk, id, phone_document_card(content, ink), ink);
    }
    terminal_pane(desk, id, ink)
}

/// The ground of the pane in front, including a terminal program's own
/// background. While waiting or under forced colors, the chrome's ground.
pub(super) fn bare_ground(desk: &Desk, t: &Tokens) -> Color {
    let fallback = t.roles.layer.ground.paint();
    if t.forced {
        return fallback;
    }
    let Some(LayoutNode::Leaf(id)) = &desk.connection.layout else {
        return fallback;
    };
    desk.connection
        .client
        .as_ref()
        .zip(desk.view_of(id))
        .and_then(|(client, view)| client.acquire_view(view))
        .map_or(fallback, |frame| grid::background(&frame))
}

fn measured_grid(host: El, id: &ResourceId, pad: f32) -> El {
    let laid = id.clone();
    host.w_full()
        .h_full()
        .on_layout(move |d: &mut Desk, [x, y, w, h]| {
            d.laid_out(
                laid.clone(),
                [x + pad, y + pad, w - 2.0 * pad, h - 2.0 * pad],
            );
        })
}

fn terminal_pane(desk: &Desk, id: &ResourceId, ink: &Tokens) -> El {
    let t = ink;
    // Under a switch's held picture, an id names the last host's terminal,
    // not the new host's view or keyboard of the same number.
    let switching = desk.held_switch().is_some();
    let keyboard = desk.keyboard().filter(|_| !switching);
    let focused = keyboard.is_some_and(|(has, _)| has == id);
    // A held picture looks as it was drawn: its focused pane lit, its
    // cursor solid, so the new connection's own frame changes nothing.
    let looks = focused
        || (keyboard.is_none()
            && (desk.link.stage.held.as_ref()).is_some_and(|held| &held.focus == id));
    let view = desk.view_of(id).filter(|_| !switching);
    perf::RENDERS.incr();
    let acquiring = Instant::now();
    let own = desk
        .connection
        .client
        .as_ref()
        .zip(view)
        .and_then(|(client, view)| client.acquire_view(view).map(|f| (f, Some(view))));
    perf::ACQUIRE.record_elapsed(acquiring);
    // A wait just shown stays a moment; until this pane's own frame, the
    // last connection's picture of it stands in, inert.
    let held = own.is_none();
    let frame = own
        .or_else(|| desk.held_frame(id).map(|f| (f, None)))
        .filter(|_| !desk.pane_wait_holds(id));
    let pad = terminal_padding();
    let host = super::questions::retirement_target(el(), super::questions::pane_focus(id));
    let host = measured_grid(host, id, pad).padding(pad);
    let Some((frame, view)) = frame else {
        perf::ACQUIRE_REJECTED.incr();
        let ground = t.roles.layer.ground.paint();
        let opening = host
            .fill(ground)
            .center()
            .children(super::status::opening(desk, id, t));
        return keyed(desk, id, stage(opening).fill(ground), t);
    };
    if desk.phone_holds_grid(id, (frame.cols, frame.rows)) {
        return held::pane(desk, id, host, &frame, t);
    }
    if let Some(view) = view.filter(|_| focused) {
        // The exact frame this build paints, for the drawn receipt.
        desk.painting(view, &frame);
    }
    let area = desk.pane_area(id).unwrap_or([0.0, 0.0]);
    // The stack's question card is about this pane: a field of it typing
    // takes the IME from the terminal.
    let editing = focused && super::inbox::ask_editing(desk, id);
    let grid_layer = terminal_layer(desk, id, &frame, looks, editing, ink);
    // A phone's switched-to pane brightens in; a first frame where the
    // ground showed fades in over it.
    let grid_layer = held::fade_in(desk, id, grid_layer, t);
    let grid_layer = match desk.link.stage.panes.reveals.get(id) {
        Some((_, fade)) => super::motion::faded(grid_layer, fade, t.motion.press, t),
        None => grid_layer,
    };
    let ground = grid::background(&frame);
    // A full-screen program's background runs on into the padding.
    let padding = grid::padding(
        &frame,
        &desk.metrics(),
        desk.grid_ink(t),
        desk.settings.terminal.padding,
        pad,
    );
    let host = host.fill(ground);
    let host = if held {
        host.inert()
    } else {
        terminal_input(host, desk, id)
    };
    let host = host
        .child(padding)
        .child(grid_layer)
        .children(overlay::history(desk, id, &frame, area, ink))
        .children(super::pane_marks::marks(desk, id, t));
    let frame = stage(host).fill(ground);
    keyed(desk, id, frame, t)
}

/// `content` filling its pane, shrinking with it rather than overflowing.
fn stage(content: El) -> El {
    let column = col().w_full().h_full().min_h(0.0);
    column.child(content.min_h(0.0).shrink())
}

fn terminal_layer(
    desk: &Desk,
    id: &ResourceId,
    frame: &phux_client_runtime::publication::GridFrame,
    focused: bool,
    editing: bool,
    ink: &Tokens,
) -> El {
    let t = ink;
    let metrics = desk.metrics();
    let keyboard = focused && desk.focused;
    let colors = desk.grid_ink(ink);
    // A trackpad part of a row into history: the grid drawn that far up,
    // the row below the viewport under it, following the fingers exactly.
    let rise = desk.glide_points(id);
    let scrolled = el()
        .child(grid::paint(
            frame,
            (keyboard, desk.blink_on),
            &metrics,
            colors,
            rise > 0.0,
            desk.grid_reader(),
        ))
        .children(overlay::link_underline(desk, id, &metrics, ink))
        .offset(0.0, -rise)
        .offset_motion(rune::Anim::INSTANT);
    let glide = grid::glide(desk.settings.terminal.cursor_smooth, t);
    let caret = grid::caret(frame, keyboard, &metrics, colors, desk.blink.glow(t), glide)
        .filter(|_| desk.exited(id).is_none());
    // The viewport's size: the fringe row runs past it, clipped.
    let mut layer = el()
        .size(
            f32::from(frame.cols) * metrics.cell_w,
            f32::from(frame.rows) * metrics.cell_h,
        )
        .child(scrolled.children(caret));
    if rise > 0.0 {
        layer = layer.clip_rounded(0.0);
    }
    // A phone's finger past history's top stretches the grid after it,
    // and a coast arriving there bounces (`desk/phone/overscroll.rs`).
    if let Some(stretch) = desk.scrollback_stretch(id) {
        layer = layer.live_offset(stretch.smooth(t.motion.page.enter));
    }
    // Under Rune's own host holding the input method raises the system's
    // soft keyboard, so the caret holds it only while the terminal asks.
    if keyboard && desk.modal().is_none() && !editing && desk.terminal_holds_ime() {
        layer = layer.child(grid::ime_layer(
            frame,
            desk.connection.preedit.as_deref(),
            &metrics,
            (t.roles.text.text.paint(), t.roles.layer.raised.paint()),
            desk.settings.option_as_meta,
        ));
    }
    layer
}

#[cfg(test)]
mod tests;
