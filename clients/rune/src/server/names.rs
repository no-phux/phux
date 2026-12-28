//! What a person calls the sessions, tabs and blocks of a computer.

use phux_client_core::blocks::{Request, title};
use phux_core::SessionKey;
use phux_core::block::CloseTarget;

use super::Server;

impl Server {
    /// What a person calls it, while it is there.
    pub(crate) fn name_of(&self, session: SessionKey, thing: CloseTarget) -> Option<String> {
        self.computer.records(|records| {
            if let CloseTarget::Session(session) = thing {
                let mut lines = records.host()?.sessions().into_iter();
                let line = lines.find(|line| line.session.key == session)?;
                return Some(line.session.name.clone());
            }
            let view = records.session(session)?;
            match thing {
                CloseTarget::Block(block) => view.block(block).map(|_| title(view, block)),
                CloseTarget::Tab(tab) => view.tab(tab).map(|_| self.own().tab_title(view, tab)),
                CloseTarget::Session(_) => None,
            }
        })
    }

    /// The name that somebody gave it. Empty: it is called like what it shows.
    pub(crate) fn given_name(&self, session: SessionKey, thing: CloseTarget) -> String {
        let given = self.computer.records(|records| {
            let view = records.session(session)?;
            match thing {
                CloseTarget::Block(block) => view.block(block)?.name.clone(),
                CloseTarget::Tab(tab) => view.tab(tab)?.name.clone(),
                CloseTarget::Session(_) => None,
            }
        });
        let of_session = || self.name_of(session, thing);
        let is_session = matches!(thing, CloseTarget::Session(_));
        let given = if is_session { of_session() } else { given };
        given.unwrap_or_default()
    }

    /// Call it that. Without a name a tab or a block gets the one back that
    /// it has by itself; a session always has one.
    pub(crate) fn rename(&mut self, thing: CloseTarget, name: &str) {
        let given = (!name.is_empty()).then(|| name.to_owned());
        let request = match (thing, given) {
            (CloseTarget::Session(_), None) => return,
            (CloseTarget::Session(session), Some(name)) => Request::rename_session(session, name),
            (CloseTarget::Tab(tab), given) => Request::rename_tab(tab, given),
            (CloseTarget::Block(block), given) => Request::rename_block(block, given),
        };
        self.change(request);
    }
}
