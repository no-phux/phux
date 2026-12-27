//! What lies beside the tab on the screen, for a finger that goes sideways:
//! the tabs of its session, and past the first or last the other sessions.

use phux_core::SessionKey;
use phux_core::block::TabKey;

use crate::desk::phone::swipe::{Beside, SessionAt, TabAt};
use crate::two::{Turn, Two, is_here};

impl Two {
    /// What is `step` places on. Past an end there is nothing.
    pub(crate) fn beside(&self, step: isize) -> Option<Beside> {
        self.tab_beside(step).or_else(|| {
            self.session_beside(step)
                .map(|key| Beside::Session(SessionAt::Key(key)))
        })
    }

    fn tabs(&self) -> Vec<TabKey> {
        let tabs = self.look(|view, _| view.tabs().map(|tab| tab.key).collect());
        tabs.unwrap_or_default()
    }

    fn tab_beside(&self, step: isize) -> Option<Beside> {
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
    fn sessions(&self) -> Vec<(SessionKey, String)> {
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
            Beside::Session(SessionAt::Key(key))
                if self.sessions().iter().any(|(other, _)| other == key) =>
            {
                self.pick_session(*key)
            }
            _ => Turn::default(),
        }
    }
}
