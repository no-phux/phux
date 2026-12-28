//! What lies beside the tab on the screen, for a finger that goes sideways:
//! the other blocks of that tab, past them the tabs of its session, and past
//! the first or last of those the other sessions.

use phux_client_core::blocks::{Own, Row, SessionView, rows, title};
use phux_core::SessionKey;
use phux_core::block::{BlockKey, TabKey};

use crate::desk::phone::swipe::{Beside, SessionAt, TabAt};
use crate::server::{Server, Turn, is_here};

/// What is in the tab on screen, or shown with it, in the order of its strip,
/// and which of it is on the screen.
pub(crate) fn blocks_here(view: &SessionView, own: &Own) -> Vec<(Row, bool)> {
    let shown = own.focused(view);
    let Some(tab) = shown.and_then(|block| view.tab_of(block)) else {
        return Vec::new();
    };
    let is_here = |row: &Row| row.tab.or_else(|| view.tab_of(row.seen_in?)) == Some(tab);
    let rows = rows(view).into_iter().filter(is_here);
    let known = |row: Row| {
        let is_shown = shown == Some(row.block);
        (row, is_shown)
    };
    rows.map(known).collect()
}

impl Server {
    fn has_here(&self, block: BlockKey) -> bool {
        let blocks = self.look(blocks_here).unwrap_or_default();
        blocks.iter().any(|(row, _)| row.block == block)
    }

    /// What is `step` places on. Past an end there is nothing.
    pub(crate) fn beside(&self, step: isize) -> Option<Beside> {
        let block = self.block_beside(step).map(TabAt::Block);
        let tab = block.map(Beside::Tab).or_else(|| self.tab_beside(step));
        tab.or_else(|| {
            self.session_beside(step)
                .map(|key| Beside::Session(SessionAt::Key(key)))
        })
    }

    fn block_beside(&self, step: isize) -> Option<BlockKey> {
        let blocks = self.look(blocks_here).unwrap_or_default();
        let at = blocks.iter().position(|(_, is_shown)| *is_shown)?;
        let (next, _) = blocks.get(at.checked_add_signed(step)?)?;
        Some(next.block)
    }

    fn tabs(&self) -> Vec<TabKey> {
        let tabs = self.look(|view, _| view.tabs().map(|tab| tab.key).collect());
        tabs.unwrap_or_default()
    }

    pub(super) fn tab_beside(&self, step: isize) -> Option<Beside> {
        let tab = self.tab()?;
        let tabs = self.tabs();
        let at = tabs.iter().position(|other| *other == tab)?;
        let next = at.checked_add_signed(step)?;
        let tab = *tabs.get(next)?;
        Some(Beside::Tab(TabAt::Key(tab)))
    }

    fn session_beside(&self, step: isize) -> Option<SessionKey> {
        let sessions = self.sessions();
        let here = self.session()?;
        let at = sessions.iter().position(|(key, _)| *key == here)?;
        let next = sessions.get(at.checked_add_signed(step)?)?;
        Some(next.0)
    }

    /// The sessions of this computer with something in them, as every list
    /// has them.
    pub(super) fn sessions(&self) -> Vec<(SessionKey, String)> {
        let sessions = self.computer.records(|records| {
            let host = records.host()?;
            let lines = host.sessions().into_iter();
            let full = lines.filter(|line| line.blocks > 0 && is_here(host, line));
            Some(
                full.map(|line| (line.session.key, line.session.name.clone()))
                    .collect(),
            )
        });
        sessions.unwrap_or_default()
    }

    /// Whether it said which sessions it has.
    pub(crate) fn has_list(&self) -> bool {
        self.computer.records(|records| records.host().is_some())
    }

    /// The session that a person calls that.
    pub(crate) fn session_named(&self, name: &str) -> Option<SessionKey> {
        self.computer.records(|records| {
            let host = records.host()?;
            let lines = host.sessions().into_iter();
            let mut here = lines.filter(|line| is_here(host, line));
            let found = here.find(|line| line.session.name == name);
            Some(found?.session.key)
        })
    }

    /// What a person calls it.
    pub(crate) fn beside_name(&self, next: &Beside) -> Option<String> {
        match next {
            Beside::Tab(TabAt::Key(tab)) => self.look(|view, own| own.tab_title(view, *tab)),
            Beside::Tab(TabAt::Block(block)) => self.look(|view, _| title(view, *block)),
            Beside::Session(SessionAt::Key(key)) => {
                let sessions = self.sessions();
                let session = sessions.into_iter().find(|(other, _)| other == key);
                session.map(|(_, name)| name)
            }
            // Those are of 1.x.
            _ => None,
        }
    }

    pub(crate) fn go_beside(&mut self, next: &Beside) -> Turn {
        match next {
            // One that was closed meanwhile is nowhere to go.
            Beside::Tab(TabAt::Key(tab)) if self.tabs().contains(tab) => self.show_tab(*tab),
            Beside::Tab(TabAt::Block(block)) if self.has_here(*block) => self.show_next(*block),
            Beside::Session(SessionAt::Key(key))
                if self.sessions().iter().any(|(other, _)| other == key) =>
            {
                self.pick_session(*key)
            }
            _ => Turn::default(),
        }
    }
}
