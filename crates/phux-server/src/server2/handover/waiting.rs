//! What clients say while a new program tries to take over: it waits, and is
//! done here or typed there.

use phux_core::Stamp;
use phux_protocol::v2::client::FromClient;

use super::super::host::Server;
use super::file::Typed;

/// Most messages of clients that wait. An upgrade is over long before a
/// person or a program gets there.
const MOST_WAITING: usize = 16 * 1024;

impl Server {
    /// The message, unless it waits until an upgrade is over or did not
    /// happen. `Err`: too many do.
    pub(in crate::server2) fn heard_now(
        &mut self,
        client: u32,
        message: FromClient,
    ) -> Result<Option<FromClient>, TooMany> {
        // One that leaves takes nothing back of what it said.
        if self.waiting.is_none() || matches!(message, FromClient::Detach(_)) {
            return Ok(Some(message));
        }
        let typed = match &message {
            FromClient::Input(input) => self.typed((client, input.stream), input),
            _ => None,
        };
        let typed = typed.and_then(Result::ok);
        let waiting = self.waiting.get_or_insert_default();
        if waiting.len() >= MOST_WAITING {
            return Err(TooMany);
        }
        waiting.push(Waits {
            client,
            message,
            typed: typed.map(|(block, input)| Typed { block, input }),
        });
        Ok(None)
    }

    /// Nothing was upgraded, so all of it is done now.
    pub(super) fn hear_what_waited(&mut self, now: Stamp) {
        for waits in self.waiting.take().unwrap_or_default() {
            if self.clients.contains_key(&waits.client) {
                self.hear(waits.client, waits.message, now);
            } else {
                self.type_again(waits.typed);
            }
        }
    }

    /// What clients typed since they are not heard any more. Whatever else
    /// they asked they ask again: they got no answer.
    pub(super) fn typed_meanwhile(&mut self) -> Vec<Typed> {
        let waiting = self.waiting.take().unwrap_or_default();
        waiting
            .into_iter()
            .filter_map(|waits| waits.typed)
            .collect()
    }

    pub(super) fn type_again(&mut self, typed: impl IntoIterator<Item = Typed>) {
        for Typed { block, input } in typed {
            if let Err(why) = self.registry.input(block, input) {
                tracing::warn!(%why, "something that was typed during the upgrade is lost");
            }
        }
    }
}

/// Something a client said meanwhile.
#[derive(Debug)]
pub(in crate::server2) struct Waits {
    client: u32,
    message: FromClient,
    /// What it types, and where: the client may be gone when it is done.
    typed: Option<Typed>,
}

/// See [`MOST_WAITING`].
#[derive(Debug)]
pub(in crate::server2) struct TooMany;
