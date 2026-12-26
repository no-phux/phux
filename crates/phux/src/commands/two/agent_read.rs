//! Reads the records of an agent's session on a 2.0 server: in order, each
//! once, and never past a hole without saying so.

use std::time::Duration;

use phux_client::agent_session::AgentEventRecord;
use phux_client::blocks::LinkError;
use phux_protocol::v2 as wire;
use phux_protocol::v2::Change;
use phux_protocol::v2::agent::{About, Page, READ, READ_ARGS, RECORDED, Read};
use phux_protocol::v2::server::ToClient;

use super::agent_log::{Found, is_missing, json, read_json};
use super::{Refusal, Two};

/// How long a server that is being replaced gets to be there again.
const BACK_WITHIN: Duration = Duration::from_secs(10);
const LOOK_AGAIN: Duration = Duration::from_millis(100);

/// Why there is nothing more to read.
pub(super) enum End {
    /// Everything that is kept was read.
    Read,
    /// The session is closed.
    Closed,
    /// Nobody wants more.
    Stopped,
    /// The server is gone.
    Disconnected,
    /// Those between these two are no longer kept.
    Lost {
        /// The last that was read.
        after: u64,
        /// The next that is there.
        next: u64,
    },
}

/// See the [module](self).
pub(super) struct Reader<'a, S> {
    session: &'a Found,
    /// How many to begin with, from the end.
    tail: Option<u64>,
    /// The number of the last that was read.
    last: Option<u64>,
    say: S,
    /// Whose session it is, once something was read.
    pub(super) about: Option<About>,
}

impl<'a, S: FnMut(AgentEventRecord)> Reader<'a, S> {
    pub(super) fn new(session: &'a Found, tail: Option<usize>, say: S) -> Self {
        Self {
            session,
            tail: tail.map(|tail| u64::try_from(tail).unwrap_or(u64::MAX)),
            last: None,
            say,
            about: None,
        }
    }

    /// Read what is kept, and then what comes, if that is to be followed.
    pub(super) async fn run(&mut self, two: &mut Two, follow: bool) -> Result<End, Refusal> {
        match self.read(two).await? {
            End::Read if follow => self.follow(two).await,
            end => Ok(end),
        }
    }

    /// Take the next record. `Some` when there is a hole before it.
    fn take(&mut self, record: AgentEventRecord) -> Option<End> {
        if let Some(after) = self.last {
            if record.seq <= after {
                return None;
            }
            if record.seq != after + 1 {
                let next = record.seq;
                return Some(End::Lost { after, next });
            }
        }
        self.last = Some(record.seq);
        (self.say)(record);
        None
    }

    /// Read everything that is kept and was not read yet.
    async fn read(&mut self, two: &mut Two) -> Result<End, Refusal> {
        loop {
            let read = Read {
                after: self.last,
                tail: self.tail,
            };
            let args = json(READ_ARGS, &read)?;
            let answer = match two.link.read_block(self.session.block, READ, args).await {
                Ok(answer) => answer,
                Err(why) if why.is_lost() => {
                    if two.is_back().await {
                        continue;
                    }
                    return Ok(End::Disconnected);
                }
                Err(why) if is_missing(&why) => return Ok(End::Closed),
                Err(why) => return Err(why.into()),
            };
            let page: Page = read_json(&answer)?;
            self.about.get_or_insert(page.about);
            // What is left out from here on would be missing. None of the
            // first ones may be, so nothing was read before the first comes.
            self.tail = None;
            self.last = self.last.or(Some(page.before));
            for record in page.records {
                let record = serde_json::from_value(record)
                    .map_err(|why| LinkError::Nonsense(why.to_string()))?;
                if let Some(end) = self.take(record) {
                    return Ok(end);
                }
            }
            if !page.more {
                return Ok(End::Read);
            }
        }
    }

    /// Go on with what comes after [`Self::read`].
    async fn follow(&mut self, two: &mut Two) -> Result<End, Refusal> {
        loop {
            let news = match two.link.next().await {
                Ok(message) => news(message, self.session.block.block),
                Err(why) if why.is_lost() => {
                    if !two.is_back().await {
                        return Ok(End::Disconnected);
                    }
                    News::Unknown
                }
                Err(why) if is_missing(&why) => return Ok(End::Closed),
                Err(why) => return Err(why.into()),
            };
            let end = match news {
                News::Record(record) if record.seq <= self.last.unwrap_or(0) + 1 => {
                    self.take(record)
                }
                News::Nothing => None,
                News::Record(_) | News::Unknown => match self.read(two).await? {
                    End::Read => None,
                    end => Some(end),
                },
            };
            if let Some(end) = end {
                return Ok(end);
            }
            let view = two.link.mirror().view();
            if view.is_none_or(|view| view.block(self.session.key).is_none()) {
                return Ok(End::Closed);
            }
        }
    }
}

impl Two {
    /// Reach the server that takes the place of the one that has just gone.
    /// `false` when none comes.
    async fn is_back(&mut self) -> bool {
        let again = async {
            while self.again().await.is_err() {
                tokio::time::sleep(LOOK_AGAIN).await;
            }
        };
        tokio::time::timeout(BACK_WITHIN, again).await.is_ok()
    }
}

/// What a message says of a session's records.
enum News {
    Record(AgentEventRecord),
    /// There may be more.
    Unknown,
    Nothing,
}

fn news(message: ToClient, session: wire::BlockKey) -> News {
    let ToClient::EventSent(event) = message else {
        return News::Nothing;
    };
    match event.event.change.known() {
        Some(Change::Custom { block, name }) if *block == session && name == RECORDED => {
            let body = event.body.as_ref();
            let record = body.and_then(|body| serde_json::from_slice(&body.bytes).ok());
            record.map_or(News::Unknown, News::Record)
        }
        Some(Change::Missed) => News::Unknown,
        _ => News::Nothing,
    }
}
