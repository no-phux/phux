//! `DATA_READ` and `DATA_WRITE`: values kept for plugins. Who listens is told
//! which one changed, and reads it.
//!
//! Who may Observe the place reads it. Who may Organize it writes. The right
//! is that place's, and a place this client can't see is not there.

use phux_core::SessionKey;
use phux_core::block::{BlockKey, TabKey};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{DataRead, DataWrite};
use phux_protocol::v2::server::DataValue;
use phux_protocol::wire::frame::ErrorCode;

use super::asks::{Answer, broken, not_allowed, not_found};
use super::client::Client;
use super::host::Server;
use crate::edge2::No;
use crate::org_store::v2::{DataKept, DataRefuse};

impl Server {
    pub(super) fn data_read(&self, client: u32, ask: &DataRead) -> Answer {
        let (kind, at) = {
            let Some(one) = self.clients.get(&client) else {
                return Ok(());
            };
            let found = self.place(one, &ask.at)?;
            if !one.may_do(phux_core::Verb::Observe) {
                return Err(not_allowed("read it"));
            }
            found
        };
        let rows = if ask.prefix == Some(true) {
            self.registry
                .stored()
                .store()
                .data_prefix(&kind, &at, &ask.key)
                .map_err(|why| broken(&why))?
        } else {
            let found = self
                .registry
                .stored()
                .store()
                .data_get(&kind, &at, &ask.key)
                .map_err(|why| broken(&why))?;
            found.map_or_default(|kept| vec![(ask.key.clone(), kept)])
        };
        say(self, client, ask.request_id, &rows);
        Ok(())
    }

    pub(super) fn data_write(&mut self, client: u32, ask: &DataWrite) -> Answer {
        let (kind, at) = {
            let Some(one) = self.clients.get(&client) else {
                return Ok(());
            };
            let found = self.place(one, &ask.at)?;
            if !one.may_do(phux_core::Verb::Organize) {
                return Err(not_allowed("write it"));
            }
            found
        };
        let value = ask.value.as_ref().map(|data| data.0.as_ref());
        let wrote = self.registry.keep_mut().store_mut().data_put(
            &kind,
            &at,
            &ask.key,
            value,
            ask.expected,
        );
        match wrote {
            Ok(revision) => {
                self.done(client, ask.request_id);
                let revision = ask.value.is_some().then_some(revision);
                let key = ask.key.clone();
                let news = self.live.data(&self.known, *ask.at, key, revision);
                self.announce(&news);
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

    fn place(&self, client: &Client, at: &wire::DataAt) -> Result<(String, Vec<u8>), No> {
        let viewer = client.viewer();
        match at {
            // Values of the host may say something of any session.
            wire::DataAt::Host if !viewer.sees_all() => Err(not_allowed("use values of the host")),
            wire::DataAt::Host => Ok(("host".to_owned(), Vec::new())),
            wire::DataAt::Session(key) => {
                let key = SessionKey::from_bytes(*key.as_bytes());
                let missing = self.known.session(key).is_none() || !viewer.sees_session(key);
                if missing {
                    return Err(not_found("that session"));
                }
                Ok(("session".to_owned(), key.as_bytes().to_vec()))
            }
            wire::DataAt::Tab(key) => {
                let key = TabKey::from_bytes(*key.as_bytes());
                let Some(tab) = self.known.tab(key) else {
                    return Err(not_found("that tab"));
                };
                if !viewer.sees_session(tab.session) {
                    return Err(not_found("that tab"));
                }
                Ok(("tab".to_owned(), key.as_bytes().to_vec()))
            }
            wire::DataAt::Block(key) => {
                let key = BlockKey::from_bytes(*key.as_bytes());
                let Some(block) = self.known.block(key) else {
                    return Err(not_found("that block"));
                };
                if !viewer.sees_row(block) {
                    return Err(not_found("that block"));
                }
                Ok(("block".to_owned(), key.as_bytes().to_vec()))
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
    use phux_protocol::kinds::{Verb, Verbs};
    use phux_protocol::v2 as wire;
    use phux_protocol::v2::client::{DataRead, DataWrite};
    use phux_protocol::wire::frame::ErrorCode;

    use super::super::client::{Out, Written};
    use super::super::fixture::{a_client, a_host};
    use super::super::host::Host;
    use crate::edge2::Viewer;

    type Tested<T = ()> = Result<T, Box<dyn std::error::Error>>;

    fn no_session(_: phux_core::SessionKey) -> bool {
        false
    }

    fn no_block(_: &phux_core::block::Block) -> bool {
        false
    }

    struct Held {
        host: Host,
        _dir: tempfile::TempDir,
        _written: Written,
    }

    fn host() -> Tested<Held> {
        let (dir, host) = a_host()?;
        let (out, written) = Out::new();
        let client = a_client(1, out);
        host.with(|server, _| server.clients.insert(1, client));
        Ok(Held {
            host,
            _dir: dir,
            _written: written,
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
            let intake = at_session(server.known.intake());
            let mut may = |may, sees| {
                if let Some(client) = server.clients.get_mut(&1) {
                    (client.may, client.sees) = (may, sees);
                }
                [&intake, &wire::DataAt::Host].map(|at| {
                    let wrote = refused(server.data_write(1, &write(*at)));
                    (wrote, refused(server.data_read(1, &read(*at))))
                })
            };
            let no = |code, reason: &str| Some((code, reason.to_owned()));
            let not_allowed = no(ErrorCode::PermissionDenied, "not_allowed");
            let not_found = no(ErrorCode::NotFound, "not_found");

            assert_eq!(
                may(Verbs::ALL, Viewer::owner()),
                [(None, None), (None, None)]
            );
            let looks = Verbs::of(&[Verb::Inventory, Verb::Observe]);
            let reads = (not_allowed.clone(), None);
            assert_eq!(may(looks, Viewer::owner()), [reads.clone(), reads]);
            // Sees nothing: a session is not there, and the host's values may
            // say something of one.
            let blind = Viewer::only(&no_session, &no_block);
            let hidden = (not_found.clone(), not_found);
            let host = (not_allowed.clone(), not_allowed);
            assert_eq!(may(Verbs::ALL, blind), [hidden, host]);
        });
        Ok(())
    }
}
