//! `DATA_READ` and `DATA_WRITE`: values kept for plugins. Who listens is told
//! which one changed, and reads it.
//!
//! Who may Observe the place reads it. Who may Organize it writes. The right
//! is that place's, and a place this client can't see is not there.

use phux_core::SessionKey;
use phux_core::block::{BlockKey, TabKey};
use phux_protocol::kinds::{Verb, Verbs};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{DataRead, DataWrite};
use phux_protocol::v2::server::DataValue;
use phux_protocol::wire::frame::ErrorCode;

use super::asks::{Answer, broken, not_allowed, not_found};
use super::client::Client;
use super::host::Server;
use super::rights::{Allowed, On};
use crate::edge2::No;
use crate::org_store::v2::{DataKept, DataRefuse};

const READS: Verbs = Verbs::of(&[Verb::Observe]);

impl Server {
    pub(super) fn data_read(&self, client: u32, ask: &DataRead) -> Answer {
        let Some(one) = self.clients.get(&client) else {
            return Ok(());
        };
        let (kind, at, may) = self.place(one, &ask.at)?;
        may.check(READS, "read it")?;
        let rows = if ask.prefix == Some(true) {
            self.registry
                .stored()
                .store()
                .and_then(|store| store.data_prefix(&kind, &at, &ask.key))
                .map_err(|why| broken(&why))?
        } else {
            let found = self
                .registry
                .stored()
                .store()
                .and_then(|store| store.data_get(&kind, &at, &ask.key))
                .map_err(|why| broken(&why))?;
            found.map_or_default(|kept| vec![(ask.key.clone(), kept)])
        };
        say(self, client, ask.request_id, &rows);
        Ok(())
    }

    pub(super) fn data_write(&mut self, client: u32, ask: &DataWrite) -> Answer {
        let Some(one) = self.clients.get(&client) else {
            return Ok(());
        };
        let (kind, at, may) = self.place(one, &ask.at)?;
        may.check(Verbs::of(&[Verb::Organize]), "write it")?;
        let value = ask.value.as_ref().map(|data| data.0.as_ref());
        let store = self.registry.keep_mut().store_mut();
        let store = store.map_err(|why| broken(&why))?;
        match store.data_put(&kind, &at, &ask.key, value, ask.expected) {
            Ok(revision) => {
                self.done(client, ask.request_id);
                let revision = ask.value.is_some().then_some(revision);
                let key = ask.key.clone();
                let news = self.live.data(&self.known, *ask.at, key, revision);
                self.announce_to(&news, |client| self.may_read(client, &ask.at));
                Ok(())
            }
            Err(DataRefuse::Reserved) => Err(refused(
                "reserved",
                "a key beginning with phux. is the server's",
            )),
            Err(DataRefuse::Bound(why)) => Err(refused("too_big", why)),
            Err(DataRefuse::Stale { current }) => Err(stale(current)),
            Err(DataRefuse::Store(why)) => Err(broken(&why)),
        }
    }

    /// Whether a value kept there is any of its business.
    fn may_read(&self, client: &Client, at: &wire::DataAt) -> bool {
        let place = self.place(client, at);
        place.is_ok_and(|(_, _, may)| may.check(READS, "read it").is_ok())
    }

    /// Where that is kept, and what the client may do there.
    fn place(&self, client: &Client, at: &wire::DataAt) -> Result<(String, Vec<u8>, Allowed), No> {
        let viewer = client.viewer();
        let kept = |kind: &str, at: &[u8], on| (kind.to_owned(), at.to_vec(), client.rights.on(on));
        match at {
            // Values of the host may say something of any session.
            wire::DataAt::Host if !viewer.sees_all() => Err(not_allowed("use values of the host")),
            wire::DataAt::Host => Ok(kept("host", &[], On::Host)),
            wire::DataAt::Session(key) => {
                let key = SessionKey::from_bytes(*key.as_bytes());
                let missing = self.known.session(key).is_none() || !viewer.sees_session(key);
                if missing {
                    return Err(not_found("that session"));
                }
                Ok(kept("session", key.as_bytes(), On::Session(key)))
            }
            wire::DataAt::Tab(key) => {
                let key = TabKey::from_bytes(*key.as_bytes());
                let Some(tab) = self.known.tab(key) else {
                    return Err(not_found("that tab"));
                };
                if !viewer.sees_session(tab.session) {
                    return Err(not_found("that tab"));
                }
                Ok(kept("tab", key.as_bytes(), On::Session(tab.session)))
            }
            wire::DataAt::Block(key) => {
                let key = BlockKey::from_bytes(*key.as_bytes());
                let Some(block) = self.known.block(key) else {
                    return Err(not_found("that block"));
                };
                if !viewer.sees_row(block) {
                    return Err(not_found("that block"));
                }
                Ok(kept("block", key.as_bytes(), On::Block(block)))
            }
        }
    }
}

fn say(server: &Server, client: u32, request_id: u32, rows: &[(String, DataKept)]) {
    if rows.is_empty() {
        server.say(client, empty(request_id));
        return;
    }
    let last = rows.len() - 1;
    for (n, (key, kept)) in rows.iter().enumerate() {
        server.say(
            client,
            DataValue {
                request_id,
                key: Some(key.clone()),
                value: Some(wire::Data(bytes::Bytes::from(kept.value.clone()))),
                revision: Some(kept.revision),
                more: (n != last).then_some(true),
            },
        );
    }
}

const fn empty(request_id: u32) -> DataValue {
    DataValue {
        request_id,
        key: None,
        value: None,
        revision: None,
        more: None,
    }
}

fn refused(reason: &str, message: &str) -> No {
    No::new(ErrorCode::InvalidCommand, reason, message.to_owned())
}

fn stale(current: u64) -> No {
    let mut no = No::new(
        ErrorCode::PreconditionFailed,
        "changed",
        format!("it is at revision {current}"),
    );
    no.refusal.why = vec![current.to_string()];
    no
}

#[cfg(test)]
mod tests {
    use bytes::BytesMut;
    use phux_core::actor::PrincipalKind;
    use phux_protocol::v2 as wire;
    use phux_protocol::v2::client::{DataRead, DataWrite};
    use phux_protocol::v2::server::ToClient;
    use phux_protocol::wire::frame::ErrorCode;
    use phux_protocol::wire::framing::split_frame;

    use super::super::client::{Out, Written};
    use super::super::fixture::{a_client, a_host};
    use super::super::host::Host;
    use super::super::rights::Rights;
    use super::super::shown::Drawn;
    use crate::policy::ConnectionGrant;
    use crate::policy::testing::{parse_scopes, scoped_grant};

    type Tested<T = ()> = Result<T, Box<dyn std::error::Error>>;

    struct Held {
        host: Host,
        _dir: tempfile::TempDir,
        written: Written,
    }

    fn host() -> Tested<Held> {
        let (dir, host) = a_host()?;
        let (out, written) = Out::new();
        let client = a_client(1, out);
        host.with(|server, _| server.clients.insert(1, client));
        Ok(Held {
            host,
            _dir: dir,
            written,
        })
    }

    fn at_session(key: phux_core::SessionKey) -> wire::DataAt {
        wire::DataAt::Session(wire::SessionKey::from_bytes(*key.as_bytes()))
    }

    fn write(at: wire::DataAt) -> DataWrite {
        DataWrite {
            request_id: 1,
            caller: None,
            at: Box::new(at),
            key: "note".to_owned(),
            value: Some(wire::Data(bytes::Bytes::from_static(b"hi"))),
            expected: None,
            asked_by: None,
        }
    }

    fn read(at: wire::DataAt) -> DataRead {
        DataRead {
            request_id: 2,
            caller: None,
            at: Box::new(at),
            key: "note".to_owned(),
            prefix: None,
            asked_by: None,
        }
    }

    /// Why it was refused.
    fn refused(answer: super::Answer) -> Option<(ErrorCode, String)> {
        answer.err().map(|no| (no.code, no.refusal.reason))
    }

    #[test]
    fn values_are_for_who_sees_their_place() -> Tested {
        let held = host()?;
        held.host.with(|server, _| {
            let intake = server.known.intake();
            let places = [at_session(intake), wire::DataAt::Host];
            let mut may = |scope: Option<String>| {
                let grant = scope.map_or_else(
                    || Ok(ConnectionGrant::owner()),
                    |scope| scoped_grant(&parse_scopes(&[&scope]), None),
                )?;
                let rights = Rights::new(&grant, false, &server.known);
                if let Some(client) = server.clients.get_mut(&1) {
                    client.rights = rights;
                }
                Ok::<_, Box<dyn std::error::Error>>(places.map(|at| {
                    let wrote = refused(server.data_write(1, &write(at)));
                    (wrote, refused(server.data_read(1, &read(at))))
                }))
            };
            let no = |code, reason: &str| Some((code, reason.to_owned()));
            let not_allowed = no(ErrorCode::PermissionDenied, "not_allowed");
            let not_found = no(ErrorCode::NotFound, "not_found");
            // The host's values may say something of any session.
            let host = (not_allowed.clone(), not_allowed.clone());

            assert_eq!(may(None)?, [(None, None), (None, None)]);
            assert_eq!(
                may(Some(format!("inventory,observe@session:{intake}")))?,
                [(not_allowed, None), host.clone()]
            );
            let elsewhere = phux_core::SessionKey::from_bytes([9; 16]);
            assert_eq!(
                may(Some(format!("*@session:{elsewhere}")))?,
                [(not_found.clone(), not_found), host]
            );
            Ok(())
        })
    }

    #[test]
    fn what_a_person_was_shown_is_not_among_the_values() -> Tested {
        let mut held = host()?;
        let shown = held.host.with(|server, now| {
            if let Some(client) = server.clients.get_mut(&1) {
                client.kind = PrincipalKind::Human;
            }
            let intake = server.known.intake();
            let session = Some(wire::SessionKey::from_bytes(*intake.as_bytes()));
            let shown = Drawn {
                session,
                ..Drawn::default()
            };
            server.shows(1, shown, now);
            let one = server.clients.get(&1).ok_or("no client")?;
            let shown = server.registry.stored().store()?;
            let shown = shown.shown(&one.caller.actor.principal)?;
            for at in [wire::DataAt::Host, at_session(intake)] {
                assert_eq!(refused(server.data_write(1, &write(at))), None);
                let all = DataRead {
                    key: String::new(),
                    prefix: Some(true),
                    ..read(at)
                };
                assert_eq!(refused(server.data_read(1, &all)), None);
            }
            Ok::<_, Box<dyn std::error::Error>>(shown)
        })?;
        assert_eq!(shown.len(), 1, "that is what must not be told");
        let mut bytes = BytesMut::new();
        while held.written.pull(&mut bytes) {}
        let mut keys = Vec::new();
        while let Some(frame) = split_frame(&mut bytes)? {
            let message = wire::FromServer::decode(&frame.freeze())?;
            if let wire::FromServer::Client(ToClient::DataValue(value)) = message
                && value.request_id == 2
            {
                keys.push(value.key);
            }
        }
        let note = Some("note".to_owned());
        assert_eq!(keys, [note.clone(), note]);
        Ok(())
    }
}
