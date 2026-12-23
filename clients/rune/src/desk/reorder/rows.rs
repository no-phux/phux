//! A sidebar row is a tab only when the session's arrangement says so.
//! Resolve both ends again on release. Never activate a background session
//! just to reorder it, or turn a split drag into a move of its lead pane.

use phux_protocol::ids::{ResourceId, SessionKey};

use super::{Desk, Grab};
use crate::desk::Tab;
use crate::desk::layout::Held;

impl Desk {
    fn row_tabs(&self, owner: SessionKey) -> Option<&[Tab]> {
        let session = self
            .connection
            .topology
            .as_ref()?
            .sessions
            .iter()
            .find(|s| s.key == Some(owner))?;
        self.connection
            .tabs
            .by_session
            .get(&session.id)
            .map(Vec::as_slice)
    }

    pub(super) fn row_tab(&self, grab: Grab) -> Option<&Tab> {
        match grab {
            Grab::Tab(id) => self.connection.tabs.list.iter().find(|tab| tab.id == id),
            Grab::Resource(id, owner) => self
                .row_tabs(owner)?
                .iter()
                .find(|tab| tab.holds(&ResourceId::local(id))),
            Grab::Split(id, owner) => self.row_tabs(owner)?.iter().find(|tab| tab.id == id),
            _ => None,
        }
    }

    /// Use the lifted row's actual height: a split may wrap onto several lines.
    pub(super) fn passing_rows(
        &self,
        held: Grab,
        target: u32,
        owner: SessionKey,
        gap: f32,
    ) -> Option<Vec<(Grab, f32)>> {
        let drawn = crate::ui::sidebar_drawn(self);
        let rows: Vec<_> = drawn
            .order
            .iter()
            .filter_map(|id| {
                let rect = Grab::Resource(id.local_id()?, owner);
                let tab = self.row_tab(rect)?;
                let grab = if tab.members().count() > 1 {
                    Grab::Split(tab.id, owner)
                } else {
                    rect
                };
                Some((grab, rect))
            })
            .collect();
        let from = rows.iter().position(|(grab, _)| *grab == held)?;
        let to = rows
            .iter()
            .position(|(_, rect)| *rect == Grab::Resource(target, owner))?;
        let step = self.connection.reorder.rects.get(&rows[from].1)?[3] + gap;
        let (range, dy) = if from < to {
            (from + 1..to + 1, -step)
        } else {
            (to..from, step)
        };
        Some(rows[range].iter().map(|(grab, _)| (*grab, dy)).collect())
    }

    /// A sibling tab is a reorder target. Unarranged rows and the source
    /// itself keep the ordinary (inert) same-session target.
    pub(super) fn sibling_target(&self, held: Grab, id: u32, owner: SessionKey) -> Option<Grab> {
        let (Grab::Resource(_, source) | Grab::Split(_, source)) = held else {
            return None;
        };
        if source != owner {
            return None;
        }
        let target = Grab::Resource(id, owner);
        (self.row_tab(held)?.id != self.row_tab(target)?.id).then_some(target)
    }

    pub(super) fn drop_split(&mut self, held: Grab, from: SessionKey, to: SessionKey) {
        let Some(tab) = self.row_tab(held).cloned() else {
            return;
        };
        self.transfer_tab(&tab, Some(from), to);
    }

    pub(super) fn reorder_rows(&mut self, held: Grab, over: Grab, owner: SessionKey) {
        let Some(from) = self.row_tab(held).map(|tab| tab.id) else {
            return;
        };
        let Some(to) = self.row_tab(over).map(|tab| tab.id) else {
            return;
        };
        let Some(client) = self.attached_client().cloned() else {
            return;
        };
        if self.selected_entry(&client).and_then(|s| s.key) == Some(owner) {
            self.move_tab(from, to);
            return;
        }
        let Some((_, revision, mut doc, _)) = client.organization().arrangement_document(&owner)
        else {
            return;
        };
        let base = Held {
            session: owner,
            revision,
        };
        if move_group(&mut doc, from, to)
            && self.write_arrangement(&client, base, &doc, "Tab not moved")
        {
            self.background_tab_moved(owner, from, to);
        }
    }
}

pub(super) fn move_group(
    doc: &mut phux_client_core::layout::ArrangementDoc,
    from: [u8; 16],
    to: [u8; 16],
) -> bool {
    let at = |id| doc.groups.iter().position(|g| g.id == id);
    let (Some(a), Some(b)) = (at(from), at(to)) else {
        return false;
    };
    doc.move_group(a, b)
}
