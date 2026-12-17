//! Session ordering and local resource membership drags share hit-tested
//! session headers and resource rows. Satellites never enter this lane.

use phux_protocol::ids::{ResourceId, SessionKey};
use rune::El;

use super::super::Tokens;
use crate::desk::{Desk, Grab};

/// One phase of a drag in the sidebar. Its moves and its drop animate:
/// the rows a held session passes step aside on their spring and a dropped
/// one settles into its place, while the held one follows the pointer
/// exactly (`motion::lifted`).
pub(super) fn dragging(d: &mut Desk, grab: Grab, drag: &rune::Drag, tx: &mut rune::Tx) {
    d.drag_reorder(grab, drag);
    if drag.phase != rune::Phase::Down {
        tx.animated();
    }
}

/// Bound sidebar drops to the list's actual scroll viewport, not its footer.
pub(super) fn region(handle: El) -> El {
    handle.on_layout_tx(|d: &mut Desk, rect, tx| {
        d.connection.reorder.sidebar_laid_out(rect);
        tx.live_only();
    })
}

/// Drag the title of a split as a unit, even with the tab strip hidden.
pub(super) fn row(row: El, pane: &super::row::Row<'_>) -> El {
    match pane.grab() {
        Some(grab @ Grab::Split(_, key)) => resource_target(
            row.help("Open · drag the whole tab to reorder or move it to another session")
                .on_drag(move |d: &mut Desk, event, tx| dragging(d, grab, event, tx)),
            pane.id,
            key,
        ),
        Some(Grab::Resource(_, key)) => resource(row, pane.id, key),
        _ => row,
    }
}

/// A local resource row drags its resource, not the session it belongs to.
pub(super) fn resource(handle: El, id: &ResourceId, session: SessionKey) -> El {
    let Some(id) = id.local_id() else {
        return handle;
    };
    let grab = Grab::Resource(id, session);
    resource_target(
        handle
            .help("Open · drag to reorder, move to another session, or join a pane")
            .on_drag(move |d: &mut Desk, drag, tx| dragging(d, grab, drag, tx)),
        &ResourceId::local(id),
        session,
    )
}

/// A split and a single row both publish their lead as a drop target.
pub(super) fn resource_target(handle: El, id: &ResourceId, session: SessionKey) -> El {
    let Some(id) = id.local_id() else {
        return handle;
    };
    let grab = Grab::Resource(id, session);
    handle.on_layout_tx(move |d: &mut Desk, rect, tx| {
        d.connection.reorder.laid_out(grab, rect);
        tx.live_only();
    })
}

/// `handle` dragging the session `key` names, outlined in the focus ring's
/// colour while a drop would land on it. A handle with no key
/// (a satellite's) stays put.
pub(super) fn reorderable(handle: El, key: Option<SessionKey>, target: bool, t: &Tokens) -> El {
    let Some(key) = key else { return handle };
    let grab = Grab::Session(key);
    let handle = handle
        .on_drag(move |d: &mut Desk, drag, tx| dragging(d, grab, drag, tx))
        .on_layout_tx(move |d: &mut Desk, rect, tx| {
            d.connection.reorder.laid_out(grab, rect);
            tx.live_only();
        });
    super::super::rows::drop_outline(handle, target, t)
}
