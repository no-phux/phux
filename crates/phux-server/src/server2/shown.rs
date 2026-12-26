//! Which session a person was shown last, so that one who names none comes back
//! to it: also after a crash or an upgrade, and with another client.

use phux_core::{SessionKey, Stamp};
use phux_protocol::kinds::Verb;
use phux_protocol::v2 as wire;

use super::client::Client;
use super::host::Server;
use super::rights::On;

impl Server {
    /// A client draws this session now. Only a person's client counts, as it
    /// does for what is unseen: an agent moves nobody.
    pub(super) fn shows(
        &mut self,
        client: u32,
        shown: (Option<wire::SessionKey>, Option<wire::BlockKey>),
        now: Stamp,
    ) {
        let Some(one) = self.clients.get_mut(&client) else {
            return;
        };
        // It says so again with every change of a pane. That is no news as long
        // as the keyboard stays: another client may have come after it.
        if shown.0.is_none() || one.shown == shown {
            return;
        }
        one.shown = shown;
        if !one.kind.is_human() || !one.rights.on(On::Host).has(Verb::Bind) {
            return;
        }
        let person = one.caller.actor.principal.clone();
        let session = shown.0.map(|key| SessionKey::from_bytes(*key.as_bytes()));
        let known = session.filter(|key| self.known.session(*key).is_some());
        let Some(session) = known else { return };
        let store = self.registry.keep_mut().store_mut();
        if let Err(why) = store.show(&person, session, now) {
            tracing::warn!(%why, "which session was shown last is not kept");
        }
    }

    /// Say in the host's view when this person was shown each session. Nobody
    /// is told what another one was looking at.
    pub(super) fn say_shown(&self, one: &Client, view: &mut wire::HostView) {
        let shown = self.registry.stored().store();
        let shown = shown.shown(&one.caller.actor.principal);
        let shown = shown.unwrap_or_else(|why| {
            tracing::warn!(%why, "which session was shown last can't be read");
            Vec::new()
        });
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
    use phux_core::PrincipalId;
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
            let gone = Some(wire::SessionKey::from_bytes([9; 16]));
            server.shows(2, (gone, None), now);
            // An agent, and the phone when it may not mark things as seen.
            for id in [1, 3] {
                server.shows(id, (session, None), now);
            }
            assert!(!is_told(server, 2)? && !is_told(server, 4)?);
            server.shows(2, (session, None), now);
            assert!(is_told(server, 2)? && !is_told(server, 4)?);
            server.shows(4, (session, None), now);
            assert!(is_told(server, 4)?);
            Ok(())
        })
    }
}
