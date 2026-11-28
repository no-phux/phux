//! The terminal area: the split tree, a neutral edge around the focused
//! pane, and draggable gutters. A lone pane with the sidebar folded goes flush.

use std::time::Instant;

use phux_client_core::layout::{LayoutNode, SplitDir};
use phux_protocol::ids::ResourceId;
use rune::{Color, Cx, El, Phase, PointerButton, Transition, col, el, row};

use super::status::placeholder;
use super::tokens::Tier;
use super::{PAD, Paint, Tokens, overlay, terminal_padding};
use crate::desk::mouse::Press;
use crate::desk::{Desk, Grab, SplitPath};
use crate::ui::Cover;
use crate::{grid, perf};
use phux_design::tokens::SPACE;

mod divider;
use divider::divider;
#[cfg(test)]
use divider::step_of;

pub fn view(desk: &Desk, ink: &Tokens, cx: &mut Cx<Desk>) -> El {
    let t = ink;
    desk.scale.set(cx.env().scale);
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
    let Some(tree) = desk.connection.layout.clone() else {
        if desk.phone.is_some() {
            return area.child(waiting());
        }
        return area.child(card(
            waiting(),
            t.roles.layer.ground.paint(),
            Lit::of(desk, false, false),
            t,
        ));
    };
    if let Some(phone) = &desk.phone {
        // A phone shows one pane at a time: with none chosen yet, the stage
        // says what is coming instead of standing blank.
        if desk.connection.shown.is_none() {
            return area.child(waiting());
        }
        return super::spatial::view(desk, phone, ink, area);
    }
    let several = matches!(tree, LayoutNode::Split { .. });
    let floor = pane_floor(desk, &tree);
    area.child(node(desk, &tree, &mut Vec::new(), several, floor, ink))
        .children(perf::hud(t))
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
    // the floor; then the other side gives up the difference.
    let share = |el: El, grow: f32, side: &LayoutNode| {
        let [w, h] = least(side, floor);
        el.grow(grow.max(0.01)).min_w(w).min_h(h)
    };
    let container = if horizontal { row() } else { col() };
    let measured = here.clone();
    container
        .key(format!("split-{here:?}"))
        .on_layout(move |d: &mut Desk, rect| d.split_laid_out(measured.clone(), [rect[2], rect[3]]))
        .grow(1.0)
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(share(el().w_full().h_full().child(first), ratio, left))
        .child(divider(here, horizontal, ratio, ink))
        .child(share(
            el().w_full().h_full().child(second),
            1.0 - ratio,
            right,
        ))
}
/// The pane's frame. Focus changes only its edge; every grid stays at full strength.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Lit {
    Resting,
    Focused,
    /// A lone pane in the folded, bare, or quick window: no rim or rounding.
    Flush,
}

impl Lit {
    fn of(desk: &Desk, several: bool, focused: bool) -> Self {
        if !several && (desk.flush() || desk.bare.is_some() || desk.quick.is_some()) {
            Self::Flush
        } else if several && focused {
            Self::Focused
        } else {
            Self::Resting
        }
    }

    const fn radius(self, t: &Tokens) -> f32 {
        if matches!(self, Self::Flush) {
            0.0
        } else {
            t.radius.md
        }
    }
}

/// Paint focus with the control-contrast edge. Its extra width also
/// distinguishes it in forced colors, where both edges use system text.
pub(super) fn card(content: El, ground: Color, lit: Lit, t: &Tokens) -> El {
    let r = lit.radius(t);
    let b = &t.roles.border;
    let (width, ink) = match lit {
        Lit::Resting => (t.space.hairline, b.base.paint()),
        Lit::Focused => (t.space.focus_ring.width, b.control.paint()),
        Lit::Flush => return card_base(content, ground, r),
    };
    let frame = card_base(content, ground, r);
    // A program can choose a background equal to CanvasText. Back the
    // thicker forced-colour focus rim with Canvas so one edge still reads.
    let frame = if lit == Lit::Focused && t.forced {
        frame.child(rim(r).border(width + t.space.hairline, t.roles.layer.ground.paint()))
    } else {
        frame
    };
    frame.child(rim(r).border(width, ink))
}

fn card_base(content: El, ground: Color, r: f32) -> El {
    el().w_full()
        .h_full()
        .radius(r)
        .continuous_corners()
        .fill(ground)
        .child(content.radius(r).continuous_corners().clip_rounded(r))
}

/// Draw over the content without affecting layout or pointer hits.
fn rim(r: f32) -> El {
    el().cover().radius(r).continuous_corners().inert()
}

/// Keep the phone document frame used by the spatial canvas.
fn phone_document_card(content: El, t: &Tokens) -> El {
    let r = t.radius.lg;
    let b = &t.roles.border;
    let base = card_base(content, t.roles.layer.ground.paint(), r);
    t.elevate(base, Tier::Raised).child(rim(r).border_gradient(
        t.space.hairline,
        b.base.paint(),
        b.muted.paint(),
    ))
}

/// Keep the pane keyed by its resource as the tree changes.
fn keyed(desk: &Desk, id: &ResourceId, card: El, t: &Tokens) -> El {
    let card = card.key(format!("pane-{id}"));
    if desk.phone.is_none() {
        return card;
    }
    card.transition(Transition::asymmetric(
        Transition::scale(t.motion.enter_scale).springs(t.motion.list),
        Transition::opacity(),
    ))
}

pub(super) fn pane(desk: &Desk, id: &ResourceId, several: bool, ink: &Tokens) -> El {
    if desk.is_document(id) {
        let t = ink;
        let content = super::documents::view(desk, id, t);
        let card = if desk.phone.is_some() {
            phone_document_card(content, t)
        } else {
            let focused = desk.keyboard().is_some_and(|(has, _)| has == id);
            let lit = Lit::of(desk, several, focused);
            card(content, t.roles.layer.ground.paint(), lit, t)
        };
        return keyed(desk, id, card, t);
    }
    terminal_pane(desk, id, several, ink)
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

fn terminal_pane(desk: &Desk, id: &ResourceId, several: bool, ink: &Tokens) -> El {
    let t = ink;
    let focused = desk.keyboard().is_some_and(|(has, _)| has == id);
    let lit = Lit::of(desk, several, focused);
    let view = desk.view_of(id);
    perf::RENDERS.incr();
    let acquiring = Instant::now();
    let frame = desk
        .connection
        .client
        .as_ref()
        .zip(view)
        .and_then(|(client, view)| client.acquire_view(view).map(|f| (f, view)));
    perf::ACQUIRE.record_elapsed(acquiring);
    let laid = id.clone();
    let pad = terminal_padding(desk);
    let host = super::questions::retirement_target(el(), super::questions::pane_focus(id))
        .w_full()
        .h_full()
        .padding(pad)
        .on_layout(move |d: &mut Desk, rect| {
            let [x, y, w, h] = rect;
            d.laid_out(
                laid.clone(),
                [x + pad, y + pad, w - 2.0 * pad, h - 2.0 * pad],
            )
        });
    let Some((frame, view)) = frame else {
        perf::ACQUIRE_REJECTED.incr();
        let ground = t.roles.layer.ground.paint();
        let words = if desk.phone.is_some() {
            super::status::opening(t)
        } else {
            rune::text("Opening…")
                .font(t.ty.caption)
                .color(t.roles.text.dim.paint())
        };
        let opening = host.fill(ground).center().child(words);
        return keyed(desk, id, framed(desk, opening, ground, lit, t), t);
    };
    if focused {
        // The exact frame this build paints, for the drawn receipt.
        desk.painting(view, &frame);
    }
    let area = desk.pane_area(id).unwrap_or([0.0, 0.0]);
    let question = focused
        .then(|| super::inbox::ask_card(desk, id, area, ink))
        .flatten();
    let editing = question.as_ref().is_some_and(|card| card.editing);
    let grid_layer = terminal_layer(desk, id, &frame, focused, editing, ink);
    let ground = grid::background(&frame);
    let joining = id
        .local_id()
        .is_some_and(|n| desk.connection.reorder.target() == Some(Grab::Pane(n)));
    let host = terminal_input(host.fill(ground), desk, id)
        .child(grid_layer)
        .children(overlay::history(desk, id, &frame, area, ink))
        .children(overlay::find_bar(desk, id, area, ink))
        .children(question.map(|card| card.content))
        .children(tab_badge(desk, id, t))
        .children(super::pane_marks::marks(desk, id, t));
    let frame = framed(desk, host, ground, lit, t).children(joining.then(|| {
        // Draw over the pane's rim so focus never hides the drop target.
        let radius = if desk.phone.is_some() {
            0.0
        } else {
            lit.radius(t)
        };
        rim(radius).border(t.space.hairline, t.roles.border.focus.paint())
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
fn framed(desk: &Desk, content: El, ground: Color, lit: Lit, t: &Tokens) -> El {
    if desk.phone.is_some() {
        return content.fill(ground);
    }
    card(content, ground, lit, t)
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
    let mut layer = el()
        .child(grid::paint(
            frame,
            keyboard,
            desk.blink_on,
            &metrics,
            ink.selection(),
            grid::Bold {
                bright: desk.file.bold_is_bright == Some(true),
                color: desk.theme().and_then(|theme| theme.bold),
            },
        ))
        .children(overlay::link_underline(desk, id, &metrics, ink));
    if keyboard && desk.modal().is_none() && !editing {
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

/// Only terminal cards install terminal mouse, drop, and history handlers.
fn terminal_input(host: El, desk: &Desk, id: &ResourceId) -> El {
    if desk.phone.is_some()
        && !desk
            .connection
            .shown
            .as_ref()
            .is_some_and(|s| &s.resource == id)
    {
        return host.inert();
    }
    let (wheel, press, moved, left, dropped, menu) = (
        id.clone(),
        id.clone(),
        id.clone(),
        id.clone(),
        id.clone(),
        id.clone(),
    );
    let pad = terminal_padding(desk);
    let linked = desk.pointer.hover.as_ref().is_some_and(|(t, _)| t == id);
    host.cursor(if linked {
        rune::Cursor::Pointer
    } else {
        rune::Cursor::Text
    })
    .on_pointer_move_local(move |d: &mut Desk, event, tx| {
        d.hover(&moved, event.x - pad, event.y - pad, tx.mods());
    })
    .on_drop_files(move |d: &mut Desk, paths, _| d.drop_files(&dropped, paths))
    .pointer_buttons([
        PointerButton::Middle,
        PointerButton::Back,
        PointerButton::Forward,
    ])
    .on_secondary_press_local(move |d: &mut Desk, event, tx| {
        let at = Press {
            phase: Phase::Down,
            x: event.x - pad,
            y: event.y - pad,
            clicks: 1,
            mods: tx.mods(),
            button: PointerButton::Secondary,
        };
        tx.blur();
        d.secondary_press(&menu, at, event.window());
    })
    .on_hover_change(move |d: &mut Desk, inside, _| {
        if !inside {
            d.pointer_left(&left);
        }
    })
    .on_wheel(move |d: &mut Desk, event, _| {
        d.wheel(&wheel, event.x - pad, event.y - pad, event.dy, event.mods);
        true
    })
    // The terminal owns the entire gesture, including stationary word holds.
    // Rune must neither add touch slop nor turn its lift into a context menu.
    .touch_drags_at_once()
    .on_drag(move |d: &mut Desk, drag, tx| terminal_drag(d, &press, drag, tx))
}

fn terminal_drag(d: &mut Desk, terminal: &ResourceId, drag: &rune::Drag, tx: &mut rune::Tx) {
    // An explicit terminal gesture returns keyboard ownership to the pane,
    // including after a question retired focus to its non-editing host.
    if drag.phase == Phase::Down {
        tx.blur();
    }
    // Drag points include the padding; the grid starts inside it.
    let pad = terminal_padding(d);
    let (x, y, mods) = (drag.x - pad, drag.y - pad, tx.mods());
    // A phone's finger scrolls, holds to select and taps (`phone/touch.rs`).
    if d.phone.is_some() && tx.button() == PointerButton::Primary {
        let step = Press {
            phase: drag.phase,
            x,
            y,
            clicks: drag.clicks,
            mods,
            button: PointerButton::Primary,
        };
        let travel = [drag.dx, drag.dy];
        let edge = drag.window_point()[0] <= crate::desk::phone::swipe::EDGE;
        return d.phone_touch(terminal, &step, travel, drag.cancelled(), edge, tx);
    }
    // Only the primary button opens links; the rest are the program's.
    let cmd = mods.cmd && tx.button() == PointerButton::Primary;
    // A phone opens links by its finger's tap alone: any other button
    // there is the program's, press and release both.
    if d.phone.is_some() || !d.press_link(terminal, drag.phase, x, y, cmd, tx) {
        let step = Press {
            phase: drag.phase,
            x,
            y,
            clicks: drag.clicks,
            mods,
            button: tx.button(),
        };
        // A cancelled gesture still releases the program's mouse, but
        // copies nothing.
        d.pointer(terminal, &step, tx);
        if drag.phase == Phase::Up && !drag.cancelled() {
            d.selection_done(tx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Key;

    fn leaf(n: u32) -> LayoutNode {
        LayoutNode::Leaf(ResourceId::local(n))
    }

    fn split(dir: SplitDir, left: LayoutNode, right: LayoutNode) -> LayoutNode {
        LayoutNode::Split {
            dir,
            ratio: 0.5,
            left: Box::new(left),
            right: Box::new(right),
        }
    }

    #[test]
    fn a_split_needs_both_sides_and_its_gutter() {
        // [1 | [2 / 3]]: two panes across, two stacked on the right.
        let tree = split(
            SplitDir::Horizontal,
            leaf(1),
            split(SplitDir::Vertical, leaf(2), leaf(3)),
        );
        assert_eq!(
            least(&tree, [100.0, 40.0]),
            [200.0 + SPACE.card_gap, 80.0 + SPACE.card_gap]
        );
        assert_eq!(
            least(&tree, [0.0; 2]),
            [SPACE.card_gap, SPACE.card_gap],
            "gutters alone"
        );
    }

    #[test]
    fn a_divider_steps_along_its_own_axis() {
        assert!(step_of(&Key::Right, true).is_some_and(|s| s > 0.0));
        assert!(step_of(&Key::Left, true).is_some_and(|s| s < 0.0));
        assert!(step_of(&Key::Down, false).is_some_and(|s| s > 0.0));
        assert!(step_of(&Key::Up, false).is_some_and(|s| s < 0.0));
        // Across its axis an arrow is the window's, not the divider's.
        assert_eq!(step_of(&Key::Up, true), None);
        assert_eq!(step_of(&Key::Right, false), None);
        assert_eq!(step_of(&Key::Enter, true), None);
    }

    #[test]
    fn the_folded_single_pane_keeps_its_actual_ground_without_rounded_corners() {
        let (_, mut rt) = crate::test_support::input_fixture_showing("\x1b]11;#182425\x07");
        rt.state.sidebar_open = false;
        rt.frame(0.0);
        assert!(rt.state.flush());
        let pane = rt.state.connection.shown.as_ref().expect("the pane");
        let frame = crate::ui::element(&rt, &super::super::questions::pane_focus(&pane.resource));
        assert!(frame.radius.abs() < f32::EPSILON);
        assert_eq!(frame.fill, crate::theme::color(0x18_24_25));
    }
}
