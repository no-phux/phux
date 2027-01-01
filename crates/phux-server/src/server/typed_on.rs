//! Who comes back on another connection types on there.
//!
//! The connection before may be silent and still open, with keys on their way
//! that arrive a minute later. The person saw none of them and typed them
//! again by then. So a client gets a token for each connection and names it
//! in its next `HELLO`. From then on nothing of the old one is heard, and the
//! client is told how much of its typing had come until then.

use std::collections::VecDeque;
use std::fmt;

use phux_core::{FreshKeys as _, PrincipalId, Stamp};
use phux_protocol::v2::TypedToken;
use phux_protocol::v2::client::FromClient;
use serde::{Deserialize, Serialize};

use super::host::Server;
use crate::state::OsKeys;

/// How many that are over are remembered. Whoever names an older one is told
/// nothing, and then says that keys may be lost.
const KEPT: usize = 512;

/// What came in on one connection.
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Typing {
    token: [u8; 16],
    /// Whose it is. The token of another is worth nothing.
    by: PrincipalId,
    /// How many keys and pastes came.
    count: u64,
}

impl fmt::Debug for Typing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Typing")
            .field("by", &self.by)
            .field("count", &self.count)
            .finish_non_exhaustive()
    }
}

impl Typing {
    pub(super) fn begins(by: PrincipalId) -> Self {
        Self {
            token: OsKeys.fresh(),
            by,
            count: 0,
        }
    }

    pub(super) const fn token(&self) -> TypedToken {
        TypedToken(self.token)
    }

    fn is(&self, token: TypedToken, by: &PrincipalId) -> bool {
        self.token == token.0 && self.by == *by
    }
}

/// Those that are over, the oldest first.
#[derive(Debug, Default)]
pub(super) struct Gone(VecDeque<Typing>);

impl Gone {
    pub(super) fn keep(&mut self, one: Typing) {
        if self.0.len() >= KEPT {
            // Most are programs that typed nothing.
            let idle = self.0.iter().position(|one| one.count == 0);
            self.0.remove(idle.unwrap_or_default());
        }
        self.0.push_back(one);
    }
}

impl Server {
    /// Hear a client, and count what it types.
    pub(super) fn hear_client(&mut self, client: u32, message: FromClient, now: Stamp) -> bool {
        let types = matches!(&message, FromClient::Input(input) if input.act.is_typing());
        let goes_on = self.hear(client, message, now);
        if let Some(one) = self.clients.get_mut(&client).filter(|_| types && goes_on) {
            one.typing.count += 1;
        }
        goes_on
    }

    /// End the connection with this token, and say how much was typed there.
    pub(super) fn types_on(&mut self, token: TypedToken, by: &PrincipalId) -> Option<u64> {
        let mut clients = self.clients.values();
        let before = clients.find(|one| one.typing.is(token, by));
        if let Some((id, out)) = before.map(|one| (one.id, one.out.clone())) {
            self.leave(id);
            out.ends();
        }
        let gone = self.gone.0.iter().find(|one| one.is(token, by));
        gone.map(|one| one.count)
    }

    /// All of them, for the next server process.
    pub(super) fn typing(&self) -> impl Iterator<Item = Typing> + '_ {
        let here = self.clients.values().map(|one| &one.typing);
        self.gone.0.iter().chain(here).cloned()
    }

    pub(super) fn remember_typing(&mut self, all: Vec<Typing>) {
        for one in all {
            self.gone.keep(one);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::client::Out;
    use crate::server::fixture::{a_client, a_host};

    /// Nobody guesses a token, and one that was overheard ends nobody.
    #[tokio::test]
    async fn the_token_of_another_changes_nothing() -> Result<(), Box<dyn std::error::Error>> {
        let (_dir, host) = a_host()?;
        host.with(|server, _| {
            let mut client = a_client(1, Out::new().0);
            client.typing.count = 3;
            let token = client.typing.token();
            server.clients.insert(1, client);
            let other = PrincipalId::Credential("another".into());
            assert_eq!(server.types_on(token, &other), None);
            assert_eq!(
                server.types_on(TypedToken([0; 16]), &PrincipalId::Owner),
                None
            );
            assert!(server.clients.contains_key(&1));

            assert_eq!(server.types_on(token, &PrincipalId::Owner), Some(3));
            assert!(!server.clients.contains_key(&1));
            // Its answer got lost, or a new program took over meanwhile.
            let left = serde_json::to_vec(&server.typing().collect::<Vec<_>>())?;
            server.gone = Gone::default();
            server.remember_typing(serde_json::from_slice(&left)?);
            assert_eq!(server.types_on(token, &other), None);
            assert_eq!(server.types_on(token, &PrincipalId::Owner), Some(3));
            Ok(())
        })
    }
}
