//! A session's row says what its terminals are up to, as the sidebar
//! does: the loudest of their marks leads (`badge::mark`), the attention
//! word stands where its pane count would, and its agents' tiles trail in
//! a compact cluster.

use rune::{El, row, text};

use super::super::super::badge;
use super::super::super::state_marks::{face, loudest, state_of, tells};
use super::super::super::tile;
use super::super::super::tokens::Paint;
use super::Rows;
use crate::activity::Mark;
use crate::addressable::{Addressable, Identity};
use crate::palette::{Item, Target};
use phux_design::State;
use phux_protocol::ids::{ResourceId, ResourceKind};

/// The most agents a row draws before it counts the rest.
const AGENTS: usize = 3;

/// What a session row draws of its terminals.
pub(super) struct SessionState {
    /// The loudest mark worth telling, if any.
    pub loudest: Option<Mark>,
    /// Its agents' identities and marks, in the server's order.
    pub agents: Vec<(Identity, Mark)>,
}

impl SessionState {
    /// The loudest mark, when it asks for a person: the word a row says
    /// in place of its pane count.
    pub(super) fn attention(&self) -> Option<Mark> {
        self.loudest.filter(|m| {
            *m == Mark::Bell
                || matches!(state_of(*m), State::NeedsYou | State::Failed | State::Done)
        })
    }
}

impl Rows<'_> {
    /// The session `item` opens and what its terminals are up to; `None`
    /// for any other row.
    pub(super) fn session(&self, item: &Item) -> Option<SessionState> {
        let Target::Session(name) = &item.target else {
            return None;
        };
        // The topology's panes, as the sidebar counts them: a session's
        // terminals whether or not this window lists them yet.
        let topology = self.desk.connection.topology.as_ref();
        let terminals: Vec<_> = (topology.into_iter().flat_map(|t| &t.panes))
            .filter(|pane| pane.session_name == *name)
            .map(|pane| &pane.terminal_id)
            .collect();
        let activities = &self.desk.activities;
        let marks = terminals.iter().map(|id| activities.mark(id));
        let agents = terminals
            .iter()
            .map(|id| (self.identity_of(id), activities.mark(id)))
            .filter(|(identity, _)| identity.agent || identity.tool.is_some())
            .collect();
        Some(SessionState {
            loudest: loudest(marks),
            agents,
        })
    }

    /// A terminal's identity: as listed, else what its agent declares.
    fn identity_of(&self, id: &ResourceId) -> Identity {
        if let Some(listed) = self.shown.iter().find(|r: &&Addressable| &r.id == id) {
            return listed.presentation(self.desk).identity;
        }
        let activities = &self.desk.activities;
        Identity {
            tool: activities.agent_kind(id).map(str::to_owned),
            agent: activities.agent_name(id).is_some(),
            ..Identity::kind(ResourceKind::Terminal)
        }
    }

    /// A session's leading mark: its loudest state's, when one tells.
    pub(super) fn session_mark(&self, state: &SessionState) -> Option<El> {
        let mark = state.loudest.filter(|m| tells(*m))?;
        Some(badge::mark(self.t, state_of(mark), self.mark_size()).a11y_hidden())
    }

    /// What the attention word says, and its ink: only needing you tints
    /// it, as a terminal row's word.
    pub(super) fn session_word(&self, state: &SessionState) -> Option<(&'static str, rune::Color)> {
        let mark = state.attention()?;
        let f = face(mark, self.t);
        let word = f.word.unwrap_or_else(|| mark.word());
        let ink = if mark.needs_you() {
            f.ink
        } else {
            self.t.roles.text.dim.paint()
        };
        (!word.is_empty()).then_some((word, ink))
    }

    /// The agents' tiles, trailing: a few, then how many more.
    pub(super) fn agent_cluster(&self, state: &SessionState, index: usize) -> Option<El> {
        if state.agents.is_empty() {
            return None;
        }
        let t = self.t;
        let size = t.icon.size.md;
        let more = state.agents.len().saturating_sub(AGENTS);
        let tiles = (state.agents.iter().take(AGENTS))
            .map(|(identity, mark)| tile::mark(identity, *mark, self.ground, size, t));
        Some(
            row()
                .key(format!("palette-agents-{index}"))
                .items_center()
                .gap(t.space.s0_5)
                .a11y_hidden()
                .children(tiles)
                .children((more > 0).then(|| {
                    text(format!("+{more}"))
                        .font(self.grid.ty.caption)
                        .color(t.roles.text.dim.paint())
                })),
        )
    }
}

/// A session's detail with its pane count dropped, for a row that says
/// its attention word there instead: `project · 3 panes` reads `project`.
pub(super) fn without_count(detail: &str) -> &str {
    detail.rsplit_once(" · ").map_or("", |(project, _)| project)
}
