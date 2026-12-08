//! The docked sidebar's trailing edge: a grip to drag it wider or narrower,
//! step it with the arrows, or double-click back to the window's width.

use rune::{El, Key, el};

use super::super::{Paint, Tokens, under_pointer};
use crate::desk::Desk;
use crate::ui::tokens::layout::{SIDEBAR_EDGE, SIDEBAR_SET};

/// The grip, laid over the edge of the docked rail; none while the
/// sidebar peeks over the panes or is folded away. Invisible at rest, it
/// shows the gutter grip's ink under the pointer. While it is held, the
/// sidebar and the stage follow the pointer exactly: a drag's moves land
/// at once, as a pane divider's do.
pub(in crate::ui) fn grip(desk: &Desk, t: &Tokens) -> Option<El> {
    if !desk.sidebar_docked() {
        return None;
    }
    let width = desk.sidebar_width();
    let line = || el().w(t.space.s0_5).h_full().radius(t.radius.full).inert();
    let grip = el()
        .key("sidebar-edge")
        .pin(Some(width - SIDEBAR_EDGE / 2.0), Some(0.0), None, Some(0.0))
        .w(SIDEBAR_EDGE)
        .center()
        // It rides the edge as the rail resizes on the drawer's spring.
        .token_motion(super::super::drawer_spring(desk, t))
        .role("separator")
        .label("Resize the sidebar")
        .range_value(
            f64::from(width),
            f64::from(SIDEBAR_SET.0),
            f64::from(desk.sidebar_widest()),
        )
        .focusable(true)
        .cursor(rune::Cursor::ResizeColumn)
        .help("Drag to resize the sidebar · double-click to reset")
        .hover_group()
        .on_key(|d: &mut Desk, event, _| {
            let way = match event.key {
                Key::Left => -1.0,
                Key::Right => 1.0,
                _ => return false,
            };
            d.step_sidebar_edge(way);
            true
        })
        .on_drag(|d: &mut Desk, drag, _| {
            d.drag_sidebar_edge(drag.phase, drag.dx, drag.cancelled());
        })
        .on_double_press(Desk::reset_sidebar_width);
    Some(grip.child(under_pointer(line().fill(t.roles.border.control.paint()))))
}
