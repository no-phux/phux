//! `host.search`: text in what blocks still hold, of whatever kind they are.
//!
//! A creator that has text to look in declares the method [`TEXT`] on the
//! flavor, and nothing here knows what it reads.

use phux_core::block::{BlockKey, Opaque};
use phux_protocol::search::{SearchPage, SearchSkipReason, TextBlock};
use phux_protocol::v2::BlockRef;
use phux_protocol::v2::host::{JSON, SearchAsked, TEXT, TextAsked};
use phux_resource::creator::Effect;
use tokio::sync::oneshot::Receiver;

use super::host::{Host, Server};
use super::rights::On;
use super::terminal::named;
use crate::creators::Method;
use crate::runtime::search::{self, Reads};

type Waiting = Receiver<Result<Opaque, phux_resource::creator::CallFailed>>;

/// A block of a flavor that has text.
#[derive(Debug)]
struct Block<'a> {
    host: &'a Host,
    client: u32,
    key: BlockKey,
}

/// One answer to `client`. What it may do is looked up for each part that is
/// read, so one that is gone ends its search. A block that left while others
/// were read gives nothing either.
pub(super) async fn page(host: &Host, client: u32, ask: &SearchAsked) -> SearchPage {
    let found = |place: usize| host.with(|server, _| server.searchable(client, ask.panes[place]));
    let mut page = search::page(ask, |place| {
        Some(found(place)?.map(|key| Block { host, client, key }))
    })
    .await;
    page.hits
        .retain(|hit| matches!(found(hit.pane.into()), Some(Ok(_))));
    page
}

impl Server {
    /// `None` when the block is not there for this client.
    fn searchable(
        &self,
        client: u32,
        block: BlockRef,
    ) -> Option<Result<BlockKey, SearchSkipReason>> {
        let one = self.clients.get(&client)?;
        let block = self.seen_block(one, block).ok()?;
        let flavor = self.registry.flavor_of(block.key);
        let text = flavor.and_then(|flavor| flavor.method(TEXT));
        // Looking changes nothing, whatever a creator calls by this name.
        let Some(text) = text.filter(|text| text.effect == Effect::Read) else {
            return Some(Err(SearchSkipReason::NoText));
        };
        let may = one.rights.check(&text.need, On::Block(block), "search it");
        may.is_ok().then_some(Ok(block.key))
    }

    fn ask_text(&mut self, client: u32, block: BlockKey, asked: TextAsked) -> Option<Waiting> {
        let bytes = serde_json::to_vec(&asked).ok()?;
        let method = Method {
            name: named(TEXT),
            args: Opaque {
                format: JSON.into(),
                bytes: bytes.into(),
            },
            names: None,
            from: self.clients.get(&client)?.caller.attribution(),
            operation: None,
        };
        self.registry.call(block, method).ok()
    }
}

impl Reads for Block<'_> {
    async fn text(&self, up: u32, then: u32) -> Result<Option<TextBlock>, SearchSkipReason> {
        let waiting = self
            .host
            .with(|server, _| server.ask_text(self.client, self.key, TextAsked { up, then }));
        let waiting = waiting.ok_or(SearchSkipReason::NoText)?;
        let said = waiting.await.ok().and_then(Result::ok);
        let read = said.and_then(|said| serde_json::from_slice::<TextBlock>(&said.bytes).ok());
        // One that goes back would never end.
        read.filter(|read| read.starts.is_empty() || read.up >= up)
            .map(Some)
            .ok_or(SearchSkipReason::NoText)
    }
}
