//! One row's worth of work, as the sidebar lists it and the tab strip
//! shows it: a tab and the panes it holds, or a resource no tab holds,
//! alone. What it is called, which pane leads it and how loudly it asks
//! for you are read here, once, for every surface that draws one.

use std::collections::HashMap;

use phux_protocol::ids::ResourceId;

use super::state_marks::loudest;
use crate::activity::{Activities, Mark};
use crate::addressable::Addressable;
use crate::desk::{Desk, Tab};

/// A tab and the panes it holds, or a resource no tab holds, alone. It
/// always holds a pane: its constructors refuse an empty one, so every
/// item has a lead.
pub(in crate::ui) struct Item<'a> {
    tab: Option<&'a Tab>,
    members: Vec<&'a Addressable>,
    /// A second view of a single pane, never another split member.
    pub(in crate::ui) companion: Option<&'a Addressable>,
}

impl<'a> Item<'a> {
    /// `tab` holding `members`, in their order; `None` when it holds none
    /// the window can show.
    pub(in crate::ui) fn tab(tab: &'a Tab, members: Vec<&'a Addressable>) -> Option<Self> {
        (!members.is_empty()).then_some(Self {
            tab: Some(tab),
            members,
            companion: None,
        })
    }

    /// `tab` with the panes of it in `all`, in its order.
    pub(in crate::ui) fn of_tab(
        tab: &'a Tab,
        all: &HashMap<&ResourceId, &'a Addressable>,
    ) -> Option<Self> {
        let members = (tab.resources.iter())
            .filter_map(|id| all.get(id).copied())
            .collect();
        Self::tab(tab, members)
    }

    /// A resource no tab holds, alone.
    pub(in crate::ui) fn alone(resource: &'a Addressable) -> Self {
        Self {
            tab: None,
            members: vec![resource],
            companion: None,
        }
    }

    /// The tab it is, if it is one.
    pub(in crate::ui) const fn as_tab(&self) -> Option<&'a Tab> {
        self.tab
    }

    /// Its panes, in their order.
    pub(in crate::ui) fn members(&self) -> &[&'a Addressable] {
        &self.members
    }

    /// The member the row is named after: the first an agent runs in, else
    /// the first. Never the loudest, so a row's name holds still.
    #[expect(clippy::expect_used, reason = "items are built from non-empty groups")]
    pub(in crate::ui) fn lead(&self, activities: &Activities) -> &'a Addressable {
        let agent = |m: &&&Addressable| activities.agent_name(&m.id).is_some();
        (self.members.iter().find(agent))
            .or_else(|| self.members.first())
            .copied()
            .expect("an item holds a member")
    }

    /// The loudest mark among its panes worth telling.
    pub(in crate::ui) fn loudest(&self, activities: &Activities) -> Option<Mark> {
        loudest(
            self.members
                .iter()
                .copied()
                .chain(self.companion)
                .map(|m| activities.mark(&m.id)),
        )
    }

    /// Its mark: the loudest worth telling, else its lead's own, so a quiet
    /// row still says it is idle.
    pub(in crate::ui) fn mark(&self, activities: &Activities) -> Mark {
        (self.loudest(activities)).unwrap_or_else(|| activities.mark(&self.lead(activities).id))
    }

    /// What it is called: its tab's given name, else its lead's.
    pub(in crate::ui) fn name(&self, desk: &Desk) -> String {
        if let Some(name) = self.tab.and_then(Tab::given_name) {
            return name.to_owned();
        }
        self.lead(&desk.activities).presentation(desk).name
    }

    /// Whether `id` is one of its panes.
    pub(in crate::ui) fn holds(&self, id: &ResourceId) -> bool {
        self.companion.is_some_and(|c| &c.id == id) || self.members.iter().any(|m| &m.id == id)
    }

    /// Whether one of its panes is the one the window shows.
    pub(in crate::ui) fn shown(&self, desk: &Desk) -> bool {
        desk.shown_resource().is_some_and(|id| self.holds(id))
    }
}
