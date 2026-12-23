//! Drag tabs and sessions within their server order, move local resources
//! between sessions, or drop one on a pane of its session to make it a tab of
//! that pane's slot. Only laid-out handles accept a drop; the server owns
//! every resulting order and membership change.

use std::collections::HashMap;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use phux_client_core::layout::leaves;
use phux_client_runtime::Client;
use phux_client_runtime::control::SessionDescriptor;
use phux_client_runtime::session_order::{self, SESSION_ORDER_KEY};
use phux_protocol::ids::{OperationId, ResourceId, SessionKey};
use phux_protocol::wire::frame::{Scope, WHOAMI_KEY, WhoamiRecord};
use rune::{Drag, Phase};

use super::Desk;
use crate::creature::{self, Stats};

mod carried;
mod keyed;
mod lift;
mod moves;
mod rows;
mod tab_order;
pub(crate) use lift::{Lift, Stance};

/// How long an order this window wrote shows without the server echoing
/// it. A write refused or lost never echoes; the server's order comes back.
const ECHO_PATIENCE: Duration = Duration::from_secs(3);

/// What a drag picked up, or is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Grab {
    Tab([u8; 16]),
    /// Local live handle and its session when the gesture started.
    Resource(u32, SessionKey),
    /// A split dragged by its sidebar title, never just its lead pane.
    Split([u8; 16], SessionKey),
    Session(SessionKey),
    /// A terminal pane of the shown layout, as a slot a resource can join.
    Pane(u32),
}

#[derive(Debug)]
struct Origin {
    point: [f32; 2],
    /// Unclipped slot position at pickup, before any edge scrolling.
    tab_x: Option<f32>,
    grab: Grab,
    /// A split may change while another client is editing its layout.
    members: Option<Vec<ResourceId>>,
}

#[derive(Default, Debug)]
pub struct Reorder {
    /// The item held and the one under the pointer, while dragging.
    pub held: Option<(Grab, Grab)>,
    /// The item held and how far it has followed the pointer across and
    /// down, while dragging, over a target or not.
    lift: Option<(Grab, [f32; 2])>,
    /// The item last dropped and when, on the desk's clock: it stays over
    /// its neighbours while it settles into its place.
    landed: Option<(Grab, f64)>,
    /// The sidebar's rows, top to bottom, as the server's news last left
    /// them, and the row its latest news carried furthest and when: it
    /// passes over its neighbours as a dropped one does (`carried`).
    seen: Vec<ResourceId>,
    carried: Option<(ResourceId, f64)>,
    /// The machine and view `seen` was drawn in: one noted in another
    /// (the person changed the view, or the window another machine) says
    /// nothing about what the news moved.
    seen_in: u64,
    /// Where the pointer pressed the item held.
    origin: Option<Origin>,
    /// Where each tab, resource row and session header last laid out.
    rects: HashMap<Grab, [f32; 4]>,
    /// The server's session order, as last heard.
    order: Vec<SessionKey>,
    /// An order this window wrote, shown over the server's until it echoes
    /// it or [`ECHO_PATIENCE`] passes.
    written: Option<(Vec<SessionKey>, Instant)>,
    /// A tab order this window wrote, shown over the arrangement's until
    /// it echoes it (`tab_order`).
    written_tabs: Option<(Vec<[u8; 16]>, Instant)>,
    /// The client the order key is watched on.
    watching: Weak<Client>,
    moves: HashMap<OperationId, moves::Move>,
    placements: Vec<moves::Placement>,
    placing: Option<moves::Placing>,
    /// The scroll viewport, excluding the sidebar's footer and other chrome.
    sidebar: Option<[f32; 4]>,
    /// The temporary rail covers pane drop targets under its entire surface.
    pub(crate) sidebar_peek: [f32; 4],
}

impl Reorder {
    pub fn laid_out(&mut self, grab: Grab, rect: [f32; 4]) {
        self.rects.insert(grab, rect);
    }

    pub const fn sidebar_laid_out(&mut self, rect: [f32; 4]) {
        self.sidebar = Some(rect);
    }

    /// The session order shown: one this window wrote, while it waits for
    /// the echo, else the server's as last heard.
    pub fn order(&self) -> &[SessionKey] {
        self.written
            .as_ref()
            .filter(|(_, at)| at.elapsed() < ECHO_PATIENCE)
            .map_or(&self.order, |(order, _)| order)
    }

    /// An order written here waits for the server's echo.
    pub(crate) const fn ahead(&self) -> bool {
        self.written.is_some()
    }

    /// Forget an order written to a server this window may no longer have.
    pub(crate) fn forget_written(&mut self) {
        self.written = None;
    }

    /// The server's order as heard: it settles an order written here once
    /// it is that order.
    fn heard(&mut self, order: Vec<SessionKey>) {
        if self.written.as_ref().is_some_and(|(w, _)| *w == order) {
            self.written = None;
        }
        self.order = order;
    }

    /// An order written here that waited too long goes. True when it did.
    fn give_up(&mut self) -> bool {
        self.written
            .take_if(|(_, at)| at.elapsed() >= ECHO_PATIENCE)
            .is_some()
    }

    /// Age the written order by `by`, as if it had been waiting that long.
    #[cfg(test)]
    pub(crate) fn age(&mut self, by: Duration) {
        if let Some((_, at)) = self.written.as_mut() {
            *at = at.checked_sub(by).unwrap_or(*at);
        }
    }

    /// The item a drop would land on, when it is not the one held.
    pub fn target(&self) -> Option<Grab> {
        self.held.and_then(|(from, over)| match (from, over) {
            (Grab::Resource(_, source) | Grab::Split(_, source), Grab::Session(to))
                if source == to =>
            {
                None
            }
            _ => (from != over).then_some(over),
        })
    }
}

/// Both axes matter: gaps, the footer and coordinates outside a handle
/// are not a drop on its nearest neighbour. Right/bottom edges are exclusive.
fn contains([x, y, w, h]: [f32; 4], [px, py]: [f32; 2]) -> bool {
    px >= x && py >= y && px < x + w && py < y + h
}

/// `keys` with `from` moved to where `to` stands in it: a drop's index is
/// in the whole stored order, never within a group.
fn moved(mut keys: Vec<SessionKey>, from: SessionKey, to: SessionKey) -> Option<Vec<SessionKey>> {
    let at = |keys: &[SessionKey], key| keys.iter().position(|k| *k == key);
    let (from, to) = (at(&keys, from)?, at(&keys, to)?);
    let key = keys.remove(from);
    keys.insert(to, key);
    Some(keys)
}

impl Desk {
    /// The sessions as the sidebar lists them: the stored order, then the
    /// rest as the server lists them. The quick terminal's is the panel's.
    pub fn ordered_sessions(&self) -> Vec<&SessionDescriptor> {
        let all = self.connection.topology.iter().flat_map(|t| &t.sessions);
        let listed =
            |s: &&SessionDescriptor| self.quick.is_some() || !super::quick::hidden(&s.name);
        let mut sessions: Vec<_> = all.filter(listed).collect();
        session_order::list(
            &mut sessions,
            self.connection.reorder.order(),
            |s| s.key,
            |s| s.touched,
        );
        sessions
    }

    /// One phase of a drag, always hit-tested in window coordinates.
    pub fn drag_reorder(&mut self, grab: Grab, drag: &Drag) {
        self.drag_at(grab, drag.phase, drag.window_point(), drag.cancelled());
    }

    pub(crate) fn drag_at(&mut self, grab: Grab, phase: Phase, point: [f32; 2], cancelled: bool) {
        let reorder = &mut self.connection.reorder;
        reorder.held = None;
        let lifted = reorder.lift.take().is_some();
        if cancelled {
            reorder.origin = None;
            return;
        }
        if phase == Phase::Down {
            let members = (self.row_tab(grab)).map(|tab| tab.members().cloned().collect());
            self.connection.reorder.origin = Some(Origin {
                tab_x: self.strip_tab_x(grab),
                point,
                grab,
                members,
            });
            return;
        }
        let over = self.drop_target(grab, point);
        if phase == Phase::Move {
            let moved = self.drag_distance(grab, point);
            self.connection.reorder.held = over.map(|over| (grab, over));
            self.connection.reorder.lift = Some((grab, moved));
            return;
        }
        let reorder = &mut self.connection.reorder;
        if lifted {
            reorder.landed = Some((grab, self.clock));
        }
        if let Some(start) = reorder.origin.take()
            && !self.unchanged(grab, &start)
        {
            return;
        }
        if let Some(target) = over.filter(|target| *target != grab) {
            self.finish_drop(grab, target);
        }
    }

    fn drag_distance(&self, grab: Grab, [x, y]: [f32; 2]) -> [f32; 2] {
        let Some(start) = &self.connection.reorder.origin else {
            return [0.0; 2];
        };
        // The lift is relative to the slot. A stationary pointer at the edge
        // still moves relative to the tab as the viewport scrolls under it.
        let scroll = start
            .tab_x
            .zip(self.strip_tab_x(grab))
            .map_or(0.0, |(then, now)| then - now);
        [x - start.point[0] + scroll, y - start.point[1]]
    }

    fn unchanged(&self, grab: Grab, start: &Origin) -> bool {
        start.grab == grab
            && start.members == (self.row_tab(grab)).map(|tab| tab.members().cloned().collect())
    }

    fn finish_drop(&mut self, grab: Grab, target: Grab) {
        match (grab, target) {
            (Grab::Tab(from), Grab::Tab(to)) => {
                self.move_tab(from, to);
            }
            (Grab::Session(from), Grab::Session(to)) => {
                self.move_session(from, to);
            }
            (Grab::Resource(id, from), Grab::Session(to)) => {
                self.move_sidebar_resource(id, from, to);
            }
            (Grab::Split(_, from), Grab::Session(to)) if from != to => {
                self.drop_split(grab, from, to);
            }
            (Grab::Tab(id), Grab::Session(to)) => self.move_sidebar_tab(id, to),
            (Grab::Resource(id, _), Grab::Pane(to)) => self.join_slot(id, to),
            (_, Grab::Resource(_, owner)) => self.reorder_rows(grab, target, owner),
            _ => {}
        }
    }

    pub(super) fn drop_target(&self, held: Grab, point: [f32; 2]) -> Option<Grab> {
        if self.sidebar_peek && contains(self.connection.reorder.sidebar_peek, point) {
            return self.sidebar_target(held, point);
        }
        // Tabs retain their strip's own reorder targets.
        if matches!(held, Grab::Tab(_))
            && let Some(tab) = self.tab_strip_target(point)
        {
            return Some(tab);
        }
        if let Grab::Resource(id, session) = held
            && let Some(pane) = self.slot_drop(id, session, point)
        {
            return Some(Grab::Pane(pane));
        }
        self.sidebar_target(held, point)
    }

    /// Whether the remembered rectangle of `grab` holds `point`.
    fn rect_hit(&self, grab: Grab, point: [f32; 2]) -> bool {
        (self.connection.reorder.rects.get(&grab)).is_some_and(|r| contains(*r, point))
    }

    /// The strip tab under `point`.
    fn tab_strip_target(&self, point: [f32; 2]) -> Option<Grab> {
        (self.connection.tabs.list.iter())
            .map(|tab| Grab::Tab(tab.id))
            .find(|grab| self.rect_hit(*grab, point))
    }

    /// Only currently drawn rows count: a fold or filter may have retired
    /// a handle while leaving its last layout rectangle behind.
    fn sidebar_target(&self, held: Grab, point: [f32; 2]) -> Option<Grab> {
        let viewport = self.connection.reorder.sidebar?;
        if !self.sidebar_shown() || !contains(viewport, point) {
            return None;
        }
        let drawn = crate::ui::sidebar_drawn(self);
        let excluded = match held {
            Grab::Tab(_) => self
                .connection
                .client
                .as_ref()
                .and_then(|client| client.selected_session()),
            _ => None,
        };
        for &(key, id) in &drawn.sessions {
            if excluded != Some(id) && self.rect_hit(Grab::Session(key), point) {
                return Some(Grab::Session(key));
            }
        }
        let (key, id) = self.hit_row(&drawn, excluded, point)?;
        Some(
            self.sibling_target(held, id, key)
                .unwrap_or(Grab::Session(key)),
        )
    }

    /// Resolve each visible lead through the same inventory the list uses,
    /// including documents and agent views without a terminal descriptor.
    fn hit_row(
        &self,
        drawn: &crate::ui::SidebarDrawn,
        excluded: Option<u32>,
        point: [f32; 2],
    ) -> Option<(SessionKey, u32)> {
        let topology = self.connection.topology.as_ref()?;
        topology
            .resources
            .iter()
            .filter(|r| excluded != Some(r.session_id) && drawn.rows.contains(&r.id))
            .find_map(|row| {
                let key = topology.session(row.session_id)?.key?;
                let id = row.id.local_id()?;
                self.rect_hit(Grab::Resource(id, key), point)
                    .then_some((key, id))
            })
    }

    /// The pane under `point` the resource `id` would join as a slot tab:
    /// one the shown layout places, of the same session, on a server that
    /// keeps slot tabs.
    fn slot_drop(&self, id: u32, session: SessionKey, point: [f32; 2]) -> Option<u32> {
        let client = self.connection.client.as_ref()?;
        let shown = self.selected_entry(client)?;
        if shown.key != Some(session)
            || !client.with_control(|control| control.slot_tabs_supported())
        {
            return None;
        }
        let under = |pane: &ResourceId| {
            let pane = self.layout_owner(pane);
            let [x, y] = *self.connection.origins.get(pane)?;
            let [w, h] = *self.connection.areas.get(pane)?;
            contains([x, y, w, h], point)
                .then(|| pane.local_id())
                .flatten()
        };
        leaves(self.connection.layout.as_ref()?)
            .iter()
            .find_map(under)
            .filter(|pane| *pane != id)
    }

    /// Make the resource `id` a tab of the slot showing `to`.
    fn join_slot(&mut self, id: u32, to: u32) {
        let Some(client) = self.connection.client.clone() else {
            return;
        };
        let Some((base, mut doc)) = self.arrangement(&client) else {
            return;
        };
        if doc
            .add_tab(&ResourceId::local(id), &ResourceId::local(to))
            .is_ok()
        {
            self.write_arrangement(&client, base, &doc, "Not added as a tab");
        }
    }

    /// Move a tab's group to where `to`'s is, in the session's arrangement,
    /// and in the strip at once. True when the move was sent to the server.
    fn move_tab(&mut self, from: [u8; 16], to: [u8; 16]) -> bool {
        let Some(client) = self.connection.client.clone() else {
            return false;
        };
        let Some((base, mut doc)) = self.arrangement(&client) else {
            return false;
        };
        let moved = rows::move_group(&mut doc, from, to)
            && self.write_arrangement(&client, base, &doc, "Tab not moved");
        if moved {
            self.tab_moved_here(from, to);
        }
        moved
    }

    /// Move session `key` one place up (`by` -1) or down (1) the sidebar's
    /// order, as its menu's Move Up and Move Down do.
    pub(in crate::desk) fn step_session_order(&mut self, key: SessionKey, by: isize) {
        let keys: Vec<_> = (self.ordered_sessions().iter())
            .filter_map(|s| s.key)
            .collect();
        let neighbour = (keys.iter().position(|k| *k == key))
            .and_then(|at| at.checked_add_signed(by))
            .and_then(|at| keys.get(at).copied());
        if let Some(to) = neighbour {
            self.move_session(key, to);
        }
    }

    /// Move a session to where `to` is, writing the whole order back. The
    /// sidebar takes the new order at once, so the dropped session lands
    /// where it was let go rather than going back until the server echoes;
    /// a write that never echoes gives way to the server's order. True when
    /// the order was sent to the server.
    fn move_session(&mut self, from: SessionKey, to: SessionKey) -> bool {
        let Some(client) = self.connection.client.clone() else {
            return false;
        };
        let keys = self
            .ordered_sessions()
            .iter()
            .filter_map(|s| s.key)
            .collect();
        let Some(keys) = moved(keys, from, to) else {
            return false;
        };
        let (key, value) = (SESSION_ORDER_KEY.to_owned(), session_order::encode(&keys));
        // Queued on the connection: the write has no local failure to hear.
        client.with_control(|control| control.set_metadata(Scope::Global, key, value));
        self.connection.reorder.written = Some((keys, Instant::now()));
        true
    }

    /// The one drain of this window's watched Global keys: the session
    /// order and keep-awake state, watched on every client, and the agent
    /// stats the fleet views ask for. True when either changed.
    pub(super) fn take_globals(&mut self, client: &Arc<Client>) -> bool {
        let mut changed =
            if Weak::ptr_eq(&self.connection.reorder.watching, &Arc::downgrade(client)) {
                false
            } else {
                // Remembered by the runtime, and asked again on every attach.
                let _ = client.with_control(|control| {
                    control.watch_global_metadata(SESSION_ORDER_KEY.to_owned())
                });
                let _ = client.with_control(|control| {
                    control.watch_global_metadata(phux_config::KeepAwake::STATUS_KEY.to_owned())
                });
                // The phone's About names the computer's phux.
                let _ = client
                    .with_control(|control| control.watch_global_metadata(WHOAMI_KEY.to_owned()));
                self.connection.reorder.watching = Arc::downgrade(client);
                let written = self.connection.reorder.written.take().is_some();
                !std::mem::take(&mut self.connection.reorder.order).is_empty() || written
            };
        for value in
            client.with_control(phux_client_runtime::control::ControlPlane::take_global_metadata)
        {
            if value.key == SESSION_ORDER_KEY {
                (self.connection.reorder).heard(session_order::decode(value.value.as_deref()));
                changed = true;
            } else if value.key == phux_config::KeepAwake::STATUS_KEY {
                self.connection.keep_awake =
                    super::keep_awake::Awake::parse(value.value.as_deref());
                changed = true;
            } else if value.key == WHOAMI_KEY {
                let record = (value.value.as_deref())
                    .and_then(|bytes| serde_json::from_slice::<WhoamiRecord>(bytes).ok());
                if let Some(native) = self.native.as_mut() {
                    native.server = record.map(|r| (r.host, r.server_version));
                }
                changed = true;
            } else if value.key == creature::KEY {
                self.fleet.here = Stats::parse(value.value.as_deref(), self.clock);
                changed = true;
            }
        }
        changed |= self.connection.reorder.give_up();
        changed |= self.give_up_tab_order(client);
        changed |= self.place_sidebar_moves(client);
        changed
    }
}

#[cfg(test)]
mod tests;
