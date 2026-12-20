//! The terminal area: the split tree, a neutral edge around the focused
//! pane, and draggable gutters. A lone pane with the sidebar folded goes flush.

use std::time::Instant;

use phux_client_core::layout::{LayoutNode, SplitDir};
use phux_protocol::ids::ResourceId;
use rune::{Color, Cx, El, col, el, row};

use super::status::placeholder;
use super::{PAD, Paint, Tokens, overlay, terminal_padding};
use crate::desk::{Desk, Grab, SplitPath};
use crate::{grid, perf};
use phux_design::tokens::SPACE;

mod card;
mod divider;
mod header;
mod held;
mod input;
mod name;
mod sized_by;
pub(super) use card::{Lit, card};
use card::{keyed, pane_card, phone_document_card, rim};
use divider::divider;
#[cfg(test)]
use divider::step_of;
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
    let Some(tree) = tree.or_else(|| held.map(|held| &held.layout)) else {
        if desk.phone.is_some() {
            return phone_wait(area).child(waiting()).children(wait());
        }
        return area.child(stage_ground(desk, t, waiting)).children(wait());
    };
    if let Some(phone) = &desk.phone {
        return phone_stage(desk, phone, area, t, waiting).children(wait());
    }
    let several = matches!(tree, LayoutNode::Split { .. });
    let floor = pane_floor(desk, tree);
    let root = root(desk, tree, several, floor, ink);
    let stands_in = layout.is_none() || switching.is_some();
    let root = if stands_in { root.inert() } else { root };
    let root = super::motion::dimmed(root, &desk.link.stage.picture, t.motion.control, t);
    area.on_layout(|d: &mut Desk, [x, y, _, _]| {
        d.connection.pane_stage_origin = [x, y];
    })
    .child(stage_ground(desk, t, waiting))
    // Each session stands in its own keyed stage, so a switch swaps the
    // content whole; the first picture after a wait still fades in.
    .child(revealed(card::staged(desk, root), desk, t))
    .children(wait())
    .children(overlay::stage_find(desk, t))
    .children(perf::hud(t))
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
        Some(held) => area.child(pane(desk, &held.focus, false, t).inert()),
        None if !shown => return phone_wait(area).child(waiting()),
        None => super::spatial::view(desk, phone, t, area),
    };
    let area = super::motion::dimmed(area, &desk.link.stage.picture, t.motion.control, t);
    revealed(area, desk, t)
}

/// An empty slot keeps the desktop stage mounted after the placeholder fades.
fn stage_ground(desk: &Desk, t: &Tokens, waiting: impl FnOnce() -> El) -> El {
    let Some((_, fade)) = &desk.link.stage.ground else {
        return el();
    };
    let lit = Lit::of(desk, false, false);
    let ground = card(waiting(), t.roles.layer.ground.paint(), lit, t)
        .key("stage-ground")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
    super::motion::faded(ground, fade, t.motion.press, t)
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

/// The fewest cells a pane is squeezed to while its window has room: a
/// prompt and a short command. Deep splits halve a pane at every level, so
/// without a floor the eighth split of a spiral draws one or two columns.
const MIN_CELLS: [f32; 2] = [20.0, 4.0];

/// The least room `tree` takes along each axis when every pane has `leaf`.
fn least(tree: &LayoutNode, leaf: [f32; 2]) -> [f32; 2] {
    match tree {
        LayoutNode::Leaf(_) => leaf,
        LayoutNode::Split {
            dir, left, right, ..
        } => {
            let (a, b) = (least(left, leaf), least(right, leaf));
            if *dir == SplitDir::Horizontal {
                [a[0] + b[0] + SPACE.card_gap, a[1].max(b[1])]
            } else {
                [a[0].max(b[0]), a[1] + b[1] + SPACE.card_gap]
            }
        }
    }
}

/// Each pane's floor in points: [`MIN_CELLS`] and its card's padding,
/// shrunk on an axis where the whole tree couldn't keep it, so the split
/// gives way before it ever overflows its window.
pub(super) fn pane_floor(desk: &Desk, tree: &LayoutNode) -> [f32; 2] {
    let Some(area) = desk.split_area() else {
        return [0.0; 2];
    };
    let metrics = desk.metrics();
    let leaf = [
        MIN_CELLS[0] * metrics.cell_w + 2.0 * PAD,
        MIN_CELLS[1] * metrics.cell_h + 2.0 * PAD,
    ];
    let (gutters, full) = (least(tree, [0.0; 2]), least(tree, leaf));
    let fit = |axis: usize| {
        let room = area[axis] - gutters[axis];
        let need = full[axis] - gutters[axis];
        if need > 0.0 {
            (room / need).clamp(0.0, 1.0)
        } else {
            1.0
        }
    };
    [leaf[0] * fit(0), leaf[1] * fit(1)]
}

/// The whole tree, in the root's container even when it is one pane: a
/// split arriving, the last one closing and zoom then keep the pane that
/// stays where it was in the tree, so it moves to its new rect on the
/// stage's spring as the same element, and only the pane that comes or
/// goes enters or leaves.
fn root(desk: &Desk, tree: &LayoutNode, several: bool, floor: [f32; 2], ink: &Tokens) -> El {
    match tree {
        LayoutNode::Leaf(id) => {
            container(&Vec::new(), true, ink).child(pane(desk, id, several, ink).grow(1.0))
        }
        LayoutNode::Split { .. } => node(desk, tree, &mut Vec::new(), several, floor, ink),
    }
}

/// The row (or column) a split at `path` lays its sides out in.
fn container(path: &SplitPath, horizontal: bool, ink: &Tokens) -> El {
    let container = if horizontal { row() } else { col() };
    let measured = path.clone();
    container
        .key(format!("split-{path:?}"))
        .transition(super::motion::split(ink))
        .on_layout(move |d: &mut Desk, rect| d.split_laid_out(measured.clone(), [rect[2], rect[3]]))
        .grow(1.0)
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
}

fn node(
    desk: &Desk,
    tree: &LayoutNode,
    path: &mut SplitPath,
    several: bool,
    floor: [f32; 2],
    ink: &Tokens,
) -> El {
    let (dir, ratio, left, right) = match tree {
        LayoutNode::Leaf(id) => return pane(desk, id, several, ink),
        LayoutNode::Split {
            dir,
            ratio,
            left,
            right,
        } => (*dir, *ratio, left, right),
    };
    let horizontal = dir == SplitDir::Horizontal;
    let here = path.clone();
    path.push(false);
    let first = node(desk, left, path, several, floor, ink);
    path.pop();
    path.push(true);
    let second = node(desk, right, path, several, floor, ink);
    path.pop();
    // Each side keeps its share unless that would squeeze a pane in it under
    // the floor; then the other side gives up the difference. A side is
    // the pane or split itself, with no holder of its own: a pane stays a
    // child of the split it was in as its neighbour comes or goes.
    let share = |el: El, grow: f32, side: &LayoutNode| {
        let [w, h] = least(side, floor);
        el.grow(grow.max(0.01)).min_w(w).min_h(h)
    };
    container(&here, horizontal, ink)
        .child(share(first, ratio, left))
        .child(divider(here, horizontal, ratio, ink).transition(super::motion::divider(ink)))
        .child(share(second, 1.0 - ratio, right))
}
/// A pane: what a feature draws (`features::pane`), a document mirror, or
/// a terminal.
pub(super) fn pane(desk: &Desk, id: &ResourceId, several: bool, ink: &Tokens) -> El {
    if let Some(content) = crate::features::pane(desk, id, ink) {
        return viewless_pane(desk, id, several, content, ink);
    }
    if desk.is_document(id) {
        let content = super::documents::view(desk, id, ink);
        return viewless_pane(desk, id, several, content, ink);
    }
    terminal_pane(desk, id, several, ink)
}

/// The card around a pane drawn without a terminal view.
fn viewless_pane(desk: &Desk, id: &ResourceId, several: bool, content: El, t: &Tokens) -> El {
    let card = if desk.phone.is_some() {
        phone_document_card(content, t)
    } else {
        let focused = desk.keyboard().is_some_and(|(has, _)| has == id);
        let lit = Lit::of(desk, several, focused);
        let parent = desk.layout_owner(id);
        let content = if parent == id {
            content
        } else {
            measured_grid(el(), parent, terminal_padding(desk)).child(content)
        };
        let content = headed(desk, id, several, focused, content, t);
        pane_card(desk, id, content, t.roles.layer.ground.paint(), lit, t)
    };
    keyed(desk, id, card, t)
}

/// `content` under `id`'s title row where the pane has one
/// (`header::shows`): above it, taking its row, or floating over its top
/// until the pointer leaves the pane with "Show toolbar on hover".
/// `content` fills what the row leaves.
fn headed(
    desk: &Desk,
    id: &ResourceId,
    several: bool,
    focused: bool,
    content: El,
    t: &Tokens,
) -> El {
    // The body gives the row its height: it shrinks rather than overflow.
    let body = content.min_h(0.0).shrink();
    // One column whether the row shows or not: a split, a close or zoom
    // that brings or takes the row leaves the body mounted where it was,
    // so the terminal moves instead of crossfading with a copy of itself.
    let column = col().w_full().h_full().min_h(0.0).hover_group();
    if !header::shows(desk, several) {
        return column.child(body).children(header::corner(desk, id, t));
    }
    let bar = header::view(desk, id, focused, t).transition(super::motion::title_row(t));
    if header::floats(desk) {
        // After the body, so it draws over the body's top.
        column.child(body).child(bar)
    } else {
        column.child(bar).child(body)
    }
}

/// The bare window's drag band shares the pane's actual ground, including
/// a terminal program's background override. While waiting or under forced
/// colors, the band uses the chrome's ground.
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

fn terminal_pane(desk: &Desk, id: &ResourceId, several: bool, ink: &Tokens) -> El {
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
    let lit = Lit::of(desk, several, looks);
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
    let pad = terminal_padding(desk);
    let host = super::questions::retirement_target(el(), super::questions::pane_focus(id));
    let host = measured_grid(host, id, pad).padding(pad);
    let Some((frame, view)) = frame else {
        perf::ACQUIRE_REJECTED.incr();
        let ground = t.roles.layer.ground.paint();
        let opening = host
            .fill(ground)
            .center()
            .children(super::status::opening(desk, id, t));
        let opening = headed(desk, id, several, focused, opening, t);
        return keyed(desk, id, framed(desk, id, opening, ground, lit, t), t);
    };
    if desk.phone_holds_grid(id, (frame.cols, frame.rows)) {
        return held::pane(desk, id, (several, focused, lit), host, &frame, t);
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
    let joining = id
        .local_id()
        .is_some_and(|n| desk.connection.reorder.target() == Some(Grab::Pane(n)));
    let host = host.fill(ground);
    let host = if held {
        host.inert()
    } else {
        terminal_input(host, desk, id)
    };
    let host = host
        .child(padding)
        .child(grid_layer)
        .children(sized_by::note(desk, id, &frame, area, held, pad, ink))
        .children(overlay::history(desk, id, &frame, area, ink))
        .children(tab_badge(desk, id, t))
        .children(super::pane_marks::marks(desk, id, t));
    let reader = desk.grid_reader();
    let host = grid::beneath_reader(host, &frame, &desk.metrics(), reader, pad);
    let host = headed(desk, id, several, looks, host, t);
    let frame = framed(desk, id, host, ground, lit, t);
    let frame = super::motion::pinched(frame, desk.pinch(id), t).children(joining.then(|| {
        // Over the rim, so focus never hides the drop target.
        let radius = if desk.phone.is_some() {
            0.0
        } else {
            lit.radius(t)
        };
        super::rows::drop_outline(rim(radius), true, t)
    }));
    keyed(desk, id, frame, t)
}

/// `2/3` in the corner of a pane among a split's tabs.
fn tab_badge(desk: &Desk, id: &ResourceId, t: &Tokens) -> Option<El> {
    let slot = (desk.connection.slots.iter()).find(|slot| slot.strip.contains(id))?;
    let at = slot.strip.iter().position(|tab| tab == id)? + 1;
    let label = format!("{at}/{}", slot.strip.len());
    Some(
        rune::text(label)
            .key(format!("slot-tab-{id}"))
            .font(t.ty.caption)
            .color(t.roles.text.dim.paint())
            .pin(None, Some(t.space.s1), Some(t.space.s2), None)
            .inert(),
    )
}

/// A pane as a card, or bare on a phone, where the terminal runs edge to edge
/// under the controls.
fn framed(desk: &Desk, id: &ResourceId, content: El, ground: Color, lit: Lit, t: &Tokens) -> El {
    if desk.phone.is_some() {
        return content.fill(ground);
    }
    pane_card(desk, id, content, ground, lit, t)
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
    let caret = grid::caret(frame, keyboard, &metrics, colors, desk.blink.glow(t), glide);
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
