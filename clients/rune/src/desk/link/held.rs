//! The last picture, held across a new connection: a retry, a host switch
//! or a fresh attach replaces the runtime client and everything it knew,
//! but the window keeps showing what it last drew, dimmed and inert, until
//! the new connection's own picture arrives. A retry's picture stays
//! through a failed dial, the banner saying so over it; a switch's stands
//! in, as it was laid out, until the new host has drawn every pane it lays
//! out (or can't be reached, or has nothing to show), then fades out
//! before the new host's picture comes up: never a blank or waiting stage.

use std::collections::HashMap;
use std::sync::Arc;

use phux_client_core::layout::LayoutNode;
use phux_client_runtime::publication::GridFrame;
use phux_protocol::ids::ResourceId;

use super::{Desk, stage};

/// How long a held picture may wait on a connection that is up.
const PATIENCE: f64 = 10.0;

/// The most panes whose last screens are remembered.
const SEEN: usize = 8;

/// The last frame of each pane drawn lately on this server. A replaced
/// client knows none of them; a pane opened before its own stream lands
/// stands in on its last screen instead of a blank wait.
#[derive(Debug, Default)]
pub(crate) struct Seen {
    server: Option<Vec<u8>>,
    /// Least recently drawn first.
    frames: Vec<(ResourceId, Arc<GridFrame>)>,
}

/// What the window last drew, without the connection that drew it.
#[derive(Debug)]
pub(crate) struct Held {
    pub(crate) layout: LayoutNode,
    pub(crate) frames: HashMap<ResourceId, Arc<GridFrame>>,
    /// The pane that had the keyboard.
    pub(crate) focus: ResourceId,
    /// The session the stage showed, so the stage keeps its key while
    /// the picture stands in.
    pub(crate) session: Option<u32>,
    /// Where its grid was, in window points.
    pub(crate) origin: Option<[f32; 2]>,
    /// Held for a move to another host, not a retry of this one.
    pub(crate) switching: bool,
    /// When (app clock) the new connection began.
    since: f64,
    /// Let go with nothing of its own drawn yet: it fades out until then.
    pub(crate) leaving: Option<f64>,
}

impl Desk {
    /// What this connection shows, to hold across its replacement, or the
    /// picture it was itself still holding (never one already going: a
    /// picture let go doesn't come back). `switching` to another host.
    pub(in crate::desk) fn hold_picture(&mut self, switching: bool) -> Option<Held> {
        let still = (self.link.stage.held.take()).filter(|held| held.leaving.is_none());
        let mut held = self.take_picture().or(still)?;
        held.switching |= switching;
        held.since = self.clock;
        Some(held)
    }

    fn take_picture(&self) -> Option<Held> {
        let client = self.connection.client.as_ref()?;
        let focus = self.connection.shown.as_ref()?.resource.clone();
        let layout =
            (self.connection.layout.clone()).unwrap_or_else(|| LayoutNode::Leaf(focus.clone()));
        let frames: HashMap<_, _> = phux_client_core::layout::leaves(&layout)
            .into_iter()
            .filter_map(|id| {
                let frame = client.acquire_view(self.view_of(&id)?)?;
                Some((id, frame))
            })
            .collect();
        let origin = self.connection.origins.get(&focus).copied();
        (!frames.is_empty()).then_some(Held {
            layout,
            frames,
            focus,
            session: self.displayed_session(),
            origin,
            switching: false,
            since: self.clock,
            leaving: None,
        })
    }

    /// The held picture of `id`, while the new connection has none of its
    /// own and hasn't given up on one (then its own stall shows).
    pub(crate) fn held_frame(&self, id: &ResourceId) -> Option<Arc<GridFrame>> {
        self.held_picture_frame(id).or_else(|| self.seen_frame(id))
    }

    fn held_picture_frame(&self, id: &ResourceId) -> Option<Arc<GridFrame>> {
        let held = self.link.stage.held.as_ref()?;
        // A switch's stands in whole, going too: the new host's stall
        // isn't its own.
        if held.switching {
            return held.frames.get(id).cloned();
        }
        // Going, it is drawn only in place of a layout, never in a new one.
        let going = held.leaving.is_some() && self.connection.layout.is_some();
        if going || self.opening_stalled(Some(id)) {
            return None;
        }
        held.frames.get(id).cloned()
    }

    /// The last screen this server drew of `id`, until its own lands or
    /// its opening gives up (then its own stall shows).
    fn seen_frame(&self, id: &ResourceId) -> Option<Arc<GridFrame>> {
        let seen = &self.link.stage.seen;
        let here =
            self.connection.view_server.is_some() && seen.server == self.connection.view_server;
        if !here || self.opening_stalled(Some(id)) {
            return None;
        }
        (seen.frames.iter())
            .find(|(seen, _)| seen == id)
            .map(|(_, frame)| Arc::clone(frame))
    }

    /// Note what each laid out pane draws now. Another server's panes are
    /// forgotten: its ids name other terminals.
    pub(in crate::desk) fn remember_frames(&mut self, client: &phux_client_runtime::Client) {
        let Some(server) = self.connection.view_server.clone() else {
            return;
        };
        let drawn: Vec<_> = (self.stage_leaves().into_iter())
            .filter_map(|id| {
                let view = self.view_of(&id)?;
                (client.view_generation(view)? > 0).then_some(())?;
                Some((id, client.acquire_view(view)?))
            })
            .collect();
        let seen = &mut self.link.stage.seen;
        if seen.server.as_ref() != Some(&server) {
            *seen = Seen {
                server: Some(server),
                frames: Vec::new(),
            };
        }
        for (id, frame) in drawn {
            seen.frames.retain(|(seen, _)| *seen != id);
            seen.frames.push((id, frame));
        }
        let over = seen.frames.len().saturating_sub(SEEN);
        seen.frames.drain(..over);
    }

    /// Drop the held picture once the new connection's own is in, or once
    /// it can't be: a pane the server no longer lists, another host that
    /// can't be reached or has nothing to show, or a wait past patience.
    /// True when it went.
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
        let known = (self.connection.topology.as_ref()).filter(|_| up);
        let gone = if held.switching {
            let empty = known.is_some_and(|topology| topology.panes.is_empty());
            let failed = !up && !stage::waits(&self.standing());
            empty || failed || self.own_picture_is_in(held)
        } else {
            // A failed dial keeps it: the banner says so over it.
            let lost = known.is_some() && !self.lists(&held.focus);
            lost || self.own_picture_is_in(held)
        };
        let late = up && self.clock >= held.since + PATIENCE;
        if !(gone || late) {
            return false;
        }
        // Standing in for the whole stage (a switch's always does), it
        // fades out before what comes next fades in: the plain stage, or
        // the new host's picture as the dimming lifts. Where the same
        // host's own picture is drawn, that one just takes its place.
        if held.switching || self.connection.layout.is_none() {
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

    /// The last host's picture, standing in for a switch's whole stage as
    /// it was laid out until it has faded out: the new host's layout and
    /// frames, whose ids may be the same numbers for other terminals, wait
    /// under it unseen.
    pub(crate) fn held_switch(&self) -> Option<&Held> {
        (self.link.stage.held.as_ref()).filter(|held| held.switching)
    }

    /// The new connection has drawn every pane the held picture stood in
    /// for: each laid out pane has its own frame, or (on the same host)
    /// none was held for it. Another host's panes are all its own.
    fn own_picture_is_in(&self, held: &Held) -> bool {
        let leaves = self.stage_leaves();
        let ready = |id: &ResourceId| {
            self.is_document(id)
                || (!held.switching && !held.frames.contains_key(id))
                || self
                    .view_of(id)
                    .zip(self.connection.client.as_ref())
                    .and_then(|(view, client)| client.view_generation(view))
                    .is_some_and(|generation| generation > 0)
        };
        !leaves.is_empty() && leaves.iter().all(ready)
    }
}
