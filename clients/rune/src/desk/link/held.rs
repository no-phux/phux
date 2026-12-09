//! The last picture, held across a new connection: a retry, a host switch
//! or a fresh attach replaces the runtime client and everything it knew,
//! but the window keeps showing what it last drew, dimmed and inert, until
//! the new connection's own picture of the same session arrives. A new
//! host whose sessions differ drops it to the plain stage instead.

use std::collections::HashMap;
use std::sync::Arc;

use phux_client_core::layout::LayoutNode;
use phux_client_runtime::publication::GridFrame;
use phux_protocol::ids::{ResourceId, SessionKey};

use super::{Desk, stage};

/// How long a held picture may wait on a connection that is up.
const PATIENCE: f64 = 10.0;

/// What the window last drew, without the connection that drew it.
#[derive(Debug)]
pub(crate) struct Held {
    pub(crate) layout: LayoutNode,
    pub(crate) frames: HashMap<ResourceId, Arc<GridFrame>>,
    /// The pane that had the keyboard.
    pub(crate) focus: ResourceId,
    /// Where its grid was, in window points.
    pub(crate) origin: Option<[f32; 2]>,
    /// The session it showed, when the server keyed it.
    session: Option<SessionKey>,
    /// Held for a move to another host, not a retry of this one.
    pub(crate) switching: bool,
    /// When (app clock) the new connection began.
    since: f64,
    /// Let go with nothing of its own drawn yet: it fades out until then.
    pub(crate) leaving: Option<f64>,
}

impl Desk {
    /// What this connection shows, to hold across its replacement, or the
    /// picture it was itself still holding. `switching` to another host.
    pub(in crate::desk) fn hold_picture(&mut self, switching: bool) -> Option<Held> {
        let mut held = self.take_picture().or_else(|| self.link.stage.held.take())?;
        held.switching |= switching;
        held.since = self.clock;
        held.leaving = None;
        Some(held)
    }

    fn take_picture(&self) -> Option<Held> {
        let client = self.connection.client.as_ref()?;
        let focus = self.connection.shown.as_ref()?.resource.clone();
        let layout = (self.connection.layout.clone()).unwrap_or_else(|| LayoutNode::Leaf(focus.clone()));
        let frames: HashMap<_, _> = phux_client_core::layout::leaves(&layout)
            .into_iter()
            .filter_map(|id| {
                let frame = client.acquire_view(self.view_of(&id)?)?;
                Some((id, frame))
            })
            .collect();
        let origin = self.connection.origins.get(&focus).copied();
        (!frames.is_empty()).then(|| Held {
            layout,
            frames,
            focus,
            origin,
            session: self.selected_key(),
            switching: false,
            since: self.clock,
            leaving: None,
        })
    }

    /// The held picture of `id`, while the new connection has none of its
    /// own and hasn't given up on one (then its own stall shows).
    pub(crate) fn held_frame(&self, id: &ResourceId) -> Option<Arc<GridFrame>> {
        let held = self.link.stage.held.as_ref()?;
        // Going, it is drawn only in place of a layout, never in a new one.
        let going = held.leaving.is_some() && self.connection.layout.is_some();
        if going || self.opening_stalled(Some(id)) {
            return None;
        }
        held.frames.get(id).cloned()
    }

    /// Drop the held picture once the new connection's own is in, or once
    /// it can't be: another host's sessions, a failure of its own, or a
    /// wait past patience. True when it went.
    pub(super) fn settle_held(&mut self) -> bool {
        let Some(held) = &self.link.stage.held else {
            return false;
        };
        if let Some(until) = held.leaving {
            let gone = self.clock >= until;
            if gone {
                self.link.stage.held = None;
            }
            return gone;
        }
        let up = self.link_is_up();
        let known = self.connection.topology.is_some() && up;
        let gone = if held.switching {
            let other = known && (held.session.is_none() || self.selected_key() != held.session);
            other || (!up && !stage::waits(&self.standing()))
        } else {
            let lost = known && !self.lists(&held.focus);
            lost || self.own_picture_is_in(held)
        };
        let late = up && self.clock >= held.since + PATIENCE;
        if !(gone || late) {
            return false;
        }
        // Standing in for the whole stage, it fades out over the plain
        // one; under a layout of the new connection's own, it just goes.
        if self.connection.layout.is_none() {
            let until = self.clock + stage::FADING;
            if let Some(held) = &mut self.link.stage.held {
                held.leaving = Some(until);
            }
        } else {
            self.link.stage.held = None;
        }
        true
    }

    /// The picture held across this connection, while it stands in: not
    /// once it is going.
    pub(crate) fn holding(&self) -> Option<&Held> {
        (self.link.stage.held.as_ref()).filter(|held| held.leaving.is_none())
    }

    /// The new connection has drawn every pane the held picture stood in
    /// for: each laid out pane has its own frame, or none was held for it.
    fn own_picture_is_in(&self, held: &Held) -> bool {
        let leaves = self.stage_leaves();
        let ready = |id: &ResourceId| {
            !held.frames.contains_key(id)
                || self
                    .view_of(id)
                    .zip(self.connection.client.as_ref())
                    .and_then(|(view, client)| client.view_generation(view))
                    .is_some_and(|generation| generation > 0)
        };
        !leaves.is_empty() && leaves.iter().all(ready)
    }

}
