//! `phux clipboard`: a program in a block copies to the clipboard of the person
//! who has that block in front, or pastes from it.
//!
//! One client is asked, and what it is given goes to nobody else. Its own
//! config decides, as for what a terminal's program writes (OSC 52).

use std::collections::BTreeSet;
use std::rc::Rc;
use std::time::Duration;

use phux_core::block::{BlockKey, Evidence};
use phux_protocol::kinds::Verb;
use phux_protocol::v2 as wire;
use phux_protocol::v2::host::clipboard::{MOST_TEXT, Refused, Reply, SECS, Wanted};
use phux_resource::creator::CallFailed;
use tokio::sync::{Notify, oneshot};

use super::audited::Deed;
use super::client::Client;
use super::host::{Host, Server};
use super::rights::On;

/// How long a client waits for a request before it has to ask again, and how
/// long a request waits for its client.
const WAITS: Duration = Duration::from_secs(SECS);
const LEFT: &str = "the person's client left, or went to something else";

type Result<T> = std::result::Result<T, CallFailed>;

/// Which clients offer their clipboard, and what is asked of them.
#[derive(Debug, Default)]
pub(super) struct Clipboards {
    offers: BTreeSet<u32>,
    waiting: Vec<Waiting>,
    /// Never reused within a server process.
    last_id: u64,
    /// Something is there to fetch.
    news: Rc<Notify>,
}

/// One request, until it is answered.
#[derive(Debug)]
struct Waiting {
    id: u64,
    block: BlockKey,
    /// Who asks.
    by: u32,
    /// The client that is asked.
    client: u32,
    /// None once the client has fetched it.
    wanted: Option<Wanted>,
    copies: bool,
    answer: oneshot::Sender<Result<Option<String>>>,
}

fn refused(why: impl Into<String>) -> CallFailed {
    CallFailed::Refused { why: why.into() }
}

impl Client {
    /// Whether it says that a person is at it, who has a clipboard.
    const fn has_clipboard(&self) -> bool {
        self.kind.is_human() && self.caller.block.is_none()
    }

    /// Whether that is known. A program in a block could say so too, and be given
    /// what is copied.
    fn is_sure(&self) -> bool {
        self.caller.evidence == Evidence::Issued
    }
}

impl Server {
    /// Whether that block is in front of the person at this client, who may type
    /// into it.
    fn has_in_front(&self, client: &Client, block: BlockKey) -> bool {
        if !client.has_clipboard() {
            return false;
        }
        let shown = self.live.in_front_of(client.id);
        shown.is_some_and(|shown| *shown.block.as_bytes() == *block.as_bytes())
            && self.may(client, block, Verb::Input)
            && self.held_from(block, client.id).is_none()
    }

    fn may(&self, client: &Client, block: BlockKey, what: Verb) -> bool {
        let known = self.known.block(block);
        known.is_some_and(|block| {
            client.viewer().sees_row(block) && client.rights.on(On::Block(block)).has(what)
        })
    }

    /// The client that a request of that block goes to: whoever typed there last,
    /// of several.
    fn whom(&self, block: BlockKey) -> Result<u32> {
        let clients = self.clients.values();
        let mut there: Vec<_> = clients
            .filter(|one| self.has_in_front(one, block))
            .map(|one| one.id)
            .collect();
        if there.is_empty() {
            return Err(refused(
                "nobody who may type into this pane has it in front",
            ));
        }
        there.retain(|one| self.clients.get(one).is_some_and(Client::is_sure));
        if there.is_empty() {
            return Err(refused(
                "phux can't tell whether the client that has this pane in front is a person's",
            ));
        }
        there.retain(|one| self.clipboards.offers.contains(one));
        let first = there
            .into_iter()
            .min_by_key(|one| self.sizes.place_of(block, *one));
        first.ok_or_else(|| {
            refused("the client that has this pane in front runs an older phux: update it there")
        })
    }

    /// As on 1.x it takes the right to type: the person may paste what is copied
    /// here into a shell.
    fn may_ask(&self, client: u32, block: BlockKey) -> bool {
        let client = self.clients.get(&client);
        client.is_some_and(|client| self.may(client, block, Verb::Input))
    }

    /// Ask for the clipboard, on behalf of a program in `block`.
    fn ask_clipboard(
        &mut self,
        by: u32,
        block: BlockKey,
        copy: Option<String>,
    ) -> Result<(u64, oneshot::Receiver<Result<Option<String>>>)> {
        if !self.may_ask(by, block) {
            return Err(refused("this client may not do that for that pane"));
        }
        if copy.as_ref().is_some_and(|text| text.len() > MOST_TEXT) {
            return Err(refused("that is more than 1 MiB"));
        }
        if copy.as_ref().is_some_and(String::is_empty) {
            return Err(refused("there is nothing to copy"));
        }
        if self.clipboards.waiting.iter().any(|one| one.block == block) {
            return Err(refused("this pane waits for the clipboard already"));
        }
        let client = self.whom(block)?;
        self.clipboards.last_id += 1;
        let id = self.clipboards.last_id;
        let (answer, answered) = oneshot::channel();
        self.clipboards.waiting.push(Waiting {
            id,
            block,
            by,
            client,
            copies: copy.is_some(),
            wanted: Some(Wanted {
                id,
                block: wire::BlockKey::from_bytes(*block.as_bytes()),
                copy,
            }),
            answer,
        });
        self.clipboards.news.notify_waiters();
        Ok((id, answered))
    }

    /// End what waits for a client that is gone, or has something else in front
    /// by now. With every step, so that whoever asked hears it at once.
    pub(super) fn settle_clipboards(&mut self) {
        if self.clipboards.waiting.is_empty() {
            return;
        }
        let waiting = std::mem::take(&mut self.clipboards.waiting);
        for one in waiting {
            let client = self.clients.get(&one.client);
            let is_there = client.is_some_and(|client| self.has_in_front(client, one.block));
            if is_there && self.may_ask(one.by, one.block) {
                self.clipboards.waiting.push(one);
            } else {
                // Whoever asked may be gone too.
                let _ = one.answer.send(Err(refused(LEFT)));
            }
        }
    }

    /// A client is gone, and with it its clipboard.
    pub(super) fn withdraw_clipboard(&mut self, client: u32) {
        self.clipboards.offers.remove(&client);
    }

    fn next_wanted(&mut self, client: u32) -> Option<Wanted> {
        let mut waiting = self.clipboards.waiting.iter_mut();
        waiting.find_map(|one| one.wanted.take_if(|_| one.client == client))
    }

    fn reply_clipboard(&mut self, client: u32, reply: Reply) -> Result<()> {
        let waiting = &mut self.clipboards.waiting;
        let at = waiting
            .iter()
            .position(|one| one.id == reply.id && one.client == client)
            .ok_or_else(|| refused("nobody waits for that any more"))?;
        let one = waiting.remove(at);
        let answer = answer_of(one.copies, reply);
        if let (Ok(Some(text)), Some(client)) = (&answer, self.clients.get(&client)) {
            let by = self.clients.get(&one.by);
            Deed::clipboard_read(one.block, text.len(), by).keep(client);
        }
        // Whoever asked may be gone.
        let _ = one.answer.send(answer);
        Ok(())
    }
}

/// What whoever asked is told.
fn answer_of(copies: bool, reply: Reply) -> Result<Option<String>> {
    let config = if copies {
        "clipboard-write"
    } else {
        "clipboard-read"
    };
    match (reply.refused, reply.text) {
        (Some(Refused::Disabled), _) => Err(refused(format!(
            "defaults.{config} is deny in the config of the person's client"
        ))),
        (Some(Refused::Declined), _) => Err(refused("the person said no")),
        (Some(Refused::Unavailable), _) => {
            Err(refused("the person's client can't reach the clipboard now"))
        }
        (None, Some(text)) if !copies && text.len() > MOST_TEXT => {
            Err(refused("what is on the clipboard is more than 1 MiB"))
        }
        (None, Some(text)) if !copies => Ok(Some(text)),
        (None, None) if copies => Ok(None),
        (None, _) => Err(refused("the person's client answered something else")),
    }
}

/// Forgets a request however the wait for it ends.
struct Unwait<'a>(&'a Host, u64);

impl Drop for Unwait<'_> {
    fn drop(&mut self) {
        let id = self.1;
        self.0
            .with(|server, _| server.clipboards.waiting.retain(|one| one.id != id));
    }
}

/// `client` copies this, or pastes, for a program in `block`.
pub(super) async fn ask(
    host: &Host,
    client: u32,
    block: wire::BlockKey,
    copy: Option<String>,
) -> Result<Option<String>> {
    let block = BlockKey::from_bytes(*block.as_bytes());
    let (id, answered) = host.with(|server, _| server.ask_clipboard(client, block, copy))?;
    let _unwait = Unwait(host, id);
    let answer = tokio::time::timeout(WAITS, answered).await;
    answer.map_or_else(
        |_| Err(refused("the person's client did not answer in time")),
        |answer| answer.unwrap_or_else(|_| Err(refused(LEFT))),
    )
}

/// The next request for `client`, which offers its clipboard with that, or
/// nothing when none comes for a while.
pub(super) async fn next(host: &Host, client: u32) -> Option<Wanted> {
    let news = host.with(|server, _| {
        // One that has left since it asked offers nothing.
        if server.clients.contains_key(&client) {
            server.clipboards.offers.insert(client);
        }
        server.clipboards.news.clone()
    });
    let wanted = async {
        loop {
            let mut told = std::pin::pin!(news.notified());
            // From here on nothing is missed.
            told.as_mut().enable();
            if let Some(wanted) = host.with(|server, _| server.next_wanted(client)) {
                return wanted;
            }
            told.await;
        }
    };
    tokio::time::timeout(WAITS, wanted).await.ok()
}

/// `client` says what became of a request.
pub(super) fn reply(host: &Host, client: u32, reply: Reply) -> Result<()> {
    host.with(|server, _| server.reply_clipboard(client, reply))
}
