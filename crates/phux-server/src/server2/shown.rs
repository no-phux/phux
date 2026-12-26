//! Which session a person was shown last, and which tab and block in it, so that
//! they come back to it: also after a crash or an upgrade, and with another
//! client.

use phux_core::block::{BlockKey, TabKey};
use phux_core::{PrincipalId, SessionKey, Stamp};
use phux_protocol::kinds::Verb;
use phux_protocol::v2 as wire;

use super::client::Client;
use super::host::Server;
use super::rights::On;
use crate::edge2::OneSession;
use crate::org_store::v2::{DataRefuse, Place};

/// What a client says that it draws.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Drawn {
    pub(super) session: Option<wire::SessionKey>,
    /// None when a block is shown by itself.
    pub(super) tab: Option<wire::TabKey>,
    /// The one that has the keyboard.
    pub(super) block: Option<wire::BlockKey>,
    /// It says that nobody looks at it, as a window behind others does.
    pub(super) is_unseen: bool,
}

impl Drawn {
    fn place(&self) -> Option<(SessionKey, Place)> {
        let session = SessionKey::from_bytes(*self.session?.as_bytes());
        let place = Place {
            tab: TabKey::from_bytes(*self.tab?.as_bytes()),
            block: self.block.map(|key| BlockKey::from_bytes(*key.as_bytes())),
        };
        Some((session, place))
    }
}

impl Client {
    /// The person at it, whose way back is kept.
    fn keeps_its_place(&self) -> Option<PrincipalId> {
        let is_kept = self.kind.is_human() && self.rights.on(On::Host).has(Verb::Bind);
        is_kept.then(|| self.caller.actor.principal.clone())
    }
}

impl Server {
    /// A client draws this session now. Only a person's client counts, as it
    /// does for what is unseen: an agent moves nobody.
    pub(super) fn shows(&mut self, client: u32, shown: Drawn, now: Stamp) {
        let Some(one) = self.clients.get(&client) else {
            return;
        };
        // It says so again with every change of a pane. That is no news as long
        // as the keyboard stays: another client may have come after it.
        let was = one.shown;
        if shown.session.is_none() || was == shown {
            return;
        }
        // What changes there does so by itself. The person is where they
        // looked last, and is back once it is seen again.
        if shown.is_unseen {
            if let Some(one) = self.clients.get_mut(&client) {
                one.shown.is_unseen = true;
            }
            return;
        }
        if was.session != shown.session {
            self.shows_no_more(client);
        }
        let Some(one) = self.clients.get_mut(&client) else {
            return;
        };
        one.shown = shown;
        let Some(person) = one.keeps_its_place() else {
            return;
        };
        let session = shown
            .session
            .map(|key| SessionKey::from_bytes(*key.as_bytes()));
        let known = session.filter(|key| self.known.session(*key).is_some());
        let Some(session) = known else { return };
        // The keyboard moves often within a tab, so that waits until the client
        // is done there.
        let is_back = was.is_unseen || was.tab != shown.tab;
        let place = shown.place().filter(|_| is_back);
        let place = place.map(|(_, place)| place);
        let store = self.registry.keep_mut().store_mut();
        let shown = store.map_err(DataRefuse::from);
        let shown = shown.and_then(|store| store.show(&person, session, place, now));
        if let Err(why) = shown {
            tracing::warn!(%why, "what was shown last is not kept");
        }
    }

    /// A client goes to another session or ends. The block it leaves is the last
    /// one of its tab, unless another client of the person was in another tab
    /// since.
    pub(super) fn shows_no_more(&mut self, client: u32) {
        let Some(one) = self.clients.get(&client) else {
            return;
        };
        let Some((person, (session, place))) = one.keeps_its_place().zip(one.shown.place()) else {
            return;
        };
        // At the server's end nothing is stored any more.
        let Ok(store) = self.registry.keep_mut().store_mut() else {
            return;
        };
        let was = store.place(&person, session).ok().flatten();
        if was.is_none_or(|was| was.tab != place.tab) {
            return;
        }
        if let Err(why) = store.put_place(&person, session, place) {
            tracing::warn!(%why, "what was shown last is not kept");
        }
    }

    /// Where this person was last in the session of `view`, as far as that is
    /// still there for them.
    pub(super) fn last_shown(
        &self,
        one: &Client,
        session: SessionKey,
        view: &OneSession<'_>,
    ) -> Option<wire::Shown> {
        let store = self.registry.stored().store().map_err(DataRefuse::from);
        let was = store.and_then(|store| store.place(&one.caller.actor.principal, session));
        let was = was.unwrap_or_else(|why| {
            tracing::warn!(%why, "what was shown last can't be read");
            None
        })?;
        let tab = self
            .known
            .tab(was.tab)
            .filter(|tab| view.has_tab(tab.key))?;
        let is_in_it = |block: &BlockKey| tab.blocks().any(|here| here == *block);
        let block = was.block.filter(is_in_it);
        let block = block.filter(|block| view.has_block(*block));
        Some(wire::Shown {
            tab: wire::TabKey::from_bytes(*tab.key.as_bytes()),
            block: block.map(|key| wire::BlockKey::from_bytes(*key.as_bytes())),
            extra: wire::Extra::new(),
        })
    }

    /// When this person was shown which session.
    pub(super) fn shown_to(&self, one: &Client) -> Vec<(SessionKey, Stamp)> {
        let store = self.registry.stored().store();
        let shown = store.and_then(|store| store.shown(&one.caller.actor.principal));
        shown.unwrap_or_else(|why| {
            tracing::warn!(%why, "which session was shown last can't be read");
            Vec::new()
        })
    }

    /// Say in the host's view when this person was shown each session. Nobody
    /// is told what another one was looking at.
    pub(super) fn say_shown(&self, one: &Client, view: &mut wire::HostView) {
        let shown = self.shown_to(one);
        for line in &mut view.sessions {
            let at = shown
                .iter()
                .find(|(key, _)| key.as_bytes() == line.session.key.as_bytes());
            line.shown_at = at.map(|(_, at)| wire::Stamp(at.as_millis()));
        }
    }
}

#[cfg(test)]
mod tests {
    use phux_core::actor::PrincipalKind;

    use super::super::client::Out;
    use super::super::fixture::{a_client, a_host};
    use super::super::rights::Rights;
    use super::*;
    use crate::policy::testing::{parse_scopes, scoped_grant};

    type Tested<T = ()> = Result<T, Box<dyn std::error::Error>>;

    /// Whether this client is told that it was shown the one session.
    fn is_told(server: &Server, client: u32) -> Tested<bool> {
        let one = server.clients.get(&client).ok_or("no client")?;
        let mut view = server.moment().host("test", &one.viewer())?;
        server.say_shown(one, &mut view);
        Ok(view.sessions.iter().any(|line| line.shown_at.is_some()))
    }

    #[test]
    fn a_person_is_told_and_nobody_else() -> Tested {
        let (_dir, host) = a_host()?;
        host.with(|server, now| {
            let phone = PrincipalId::Credential("phone".to_owned());
            let clients = [
                (1, PrincipalId::Owner, PrincipalKind::Agent, true),
                (2, PrincipalId::Owner, PrincipalKind::Human, true),
                (3, phone.clone(), PrincipalKind::Human, false),
                (4, phone, PrincipalKind::Human, true),
            ];
            let session = server.known.intake();
            let sees = format!("inventory,observe@session:{session}");
            let guest = scoped_grant(&parse_scopes(&[&sees]), None)?;
            let session = Some(wire::SessionKey::from_bytes(*session.as_bytes()));
            for (id, principal, kind, may) in clients {
                let mut client = a_client(id, Out::new().0);
                client.caller.actor.principal = principal;
                client.kind = kind;
                if !may {
                    client.rights = Rights::new(&guest, false, &server.known);
                }
                server.clients.insert(id, client);
            }
            let on = |session| Drawn {
                session,
                ..Drawn::default()
            };
            let gone = Some(wire::SessionKey::from_bytes([9; 16]));
            server.shows(2, on(gone), now);
            // An agent, and the phone when it may not mark things as seen.
            for id in [1, 3] {
                server.shows(id, on(session), now);
            }
            assert!(!is_told(server, 2)? && !is_told(server, 4)?);
            server.shows(2, on(session), now);
            assert!(is_told(server, 2)? && !is_told(server, 4)?);
            server.shows(4, on(session), now);
            assert!(is_told(server, 4)?);
            Ok(())
        })
    }
}
