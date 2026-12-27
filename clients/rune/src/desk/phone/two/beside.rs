//! What lies beside the tab on the screen, for a finger that goes sideways:
//! the tabs of its session, and past the first or last the other sessions.

use phux_core::SessionKey;
use phux_core::block::TabKey;

use crate::desk::phone::swipe::Beside;
use crate::two::{Turn, Two, is_here};

impl Two {
    /// What is `step` places on. Past an end there is nothing.
    pub(crate) fn beside(&self, step: isize) -> Option<Beside> {
        self.tab_beside(step)
            .or_else(|| self.session_beside(step).map(Beside::Session))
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
        (next < tabs.len()).then_some(Beside::Tab(next))
    }

    fn session_beside(&self, step: isize) -> Option<String> {
        let sessions = self.sessions();
        let here = self.session()?;
        let at = sessions.iter().position(|(key, _)| *key == here)?;
        let next = sessions.get(at.checked_add_signed(step)?)?;
        Some(next.1.clone())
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

    /// What a person calls it.
    pub(crate) fn beside_name(&self, next: &Beside) -> Option<String> {
        match next {
            Beside::Tab(at) => {
                let tab = *self.tabs().get(*at)?;
                self.look(|view, own| own.tab_title(view, tab))
            }
            Beside::Session(name) => Some(name.clone()),
        }
    }

    pub(crate) fn go_beside(&mut self, next: &Beside) -> Turn {
        match next {
            Beside::Tab(at) => {
                let tab = self.tabs().get(*at).copied();
                tab.map_or_else(Turn::default, |tab| self.show_tab(tab))
            }
            Beside::Session(name) => {
                let sessions = self.sessions();
                let session = sessions.iter().find(|(_, other)| other == name);
                match session {
                    Some((key, _)) => self.pick_session(*key),
                    None => Turn::default(),
                }
            }
        }
    }
}
