//! What `OpenCode` has of a session at one moment.

use std::collections::BTreeMap;

use phux_protocol::v2::talk::{Entry, MAX_CUT_BYTES, MAX_ENTRIES};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::value::RawValue;

use super::Shared;
use super::asks::{Form, Permission};
use super::event::Item;
use super::http::{Failed, segment};
use super::message::{Message, Model, system};

/// Messages that are asked for at a time.
const PAGE: usize = 20;
/// Most pages that are read, as a message may show nothing.
const MAX_PAGES: usize = 40;

/// How `OpenCode` answers most questions.
#[derive(Debug, Deserialize)]
pub(super) struct Data<T> {
    pub(super) data: T,
}

#[derive(Debug, Deserialize)]
pub(super) struct Info {
    pub(super) version: String,
}

#[derive(Debug, Deserialize)]
pub(super) struct Session {
    #[serde(rename = "parentID")]
    pub(super) parent: Option<String>,
    pub(super) title: Option<String>,
    pub(super) agent: Option<String>,
    pub(super) model: Option<Model>,
    pub(super) revert: Option<Revert>,
}

/// A person went back to before this message, and has said nothing since.
#[derive(Debug, Deserialize)]
pub(super) struct Revert {
    #[serde(rename = "messageID")]
    message: String,
}

/// The sessions whose agent works.
pub(super) type Active = Data<BTreeMap<String, Any>>;

/// Something that may be of a kind that phux does not know.
type Any = Box<RawValue>;

#[derive(Debug, Deserialize)]
struct Page {
    data: Vec<Any>,
    cursor: Cursor,
}

#[derive(Debug, Deserialize)]
struct Cursor {
    next: Option<String>,
}

/// Something that waits for the agent.
#[derive(Debug, Deserialize)]
struct Waiting {
    id: String,
    #[serde(flatten)]
    item: Item,
}

/// The messages of a session, as entries.
#[derive(Debug, Default)]
pub(super) struct Said {
    /// The newest message first, each with its entries in their order.
    newest: Vec<Vec<Entry>>,
    pub(super) older: bool,
    pub(super) agent: Option<String>,
    pub(super) model: Option<Model>,
    count: usize,
    bytes: usize,
}

impl Said {
    fn take(&mut self, message: Message) {
        if let Message::Assistant(said) = &message
            && self.agent.is_none()
        {
            self.agent.clone_from(&said.agent);
            self.model.clone_from(&said.model);
        }
        let entries = message.entries();
        self.count += entries.len();
        self.bytes += entries.iter().map(|entry| entry.text.len()).sum::<usize>();
        self.newest.push(entries);
    }

    const fn is_full(&self) -> bool {
        self.count > MAX_ENTRIES || self.bytes > MAX_CUT_BYTES
    }

    /// The oldest first.
    pub(super) fn entries(self) -> Vec<Entry> {
        self.newest.into_iter().rev().flatten().collect()
    }
}

/// Those that phux knows the kind of.
fn known<T: DeserializeOwned>(all: Vec<Any>) -> impl Iterator<Item = T> {
    all.into_iter().filter_map(|one| {
        let read = serde_json::from_str(one.get());
        read.inspect_err(|error| tracing::debug!(%error, "something of OpenCode reads otherwise"))
            .ok()
    })
}

impl Shared {
    fn path(&self, what: &str) -> String {
        format!("/session/{}/{what}", segment(&self.root))
    }

    /// What this session of the talk asks now.
    pub(super) async fn read_asks(&self, session: &str) -> Result<(), Failed> {
        let path = |what: &str| format!("/session/{}/{what}", segment(session));
        let permissions = self.http.get::<Data<Vec<Any>>>(&path("permission")).await?;
        let forms = self.http.get::<Data<Vec<Any>>>(&path("form")).await?;
        let mut asks = self.asks.borrow_mut();
        asks.remove_of(session);
        for permission in known::<Permission>(permissions.data) {
            asks.permission(permission, session != self.root);
        }
        for form in known::<Form>(forms.data) {
            asks.form(form);
        }
        Ok(())
    }

    /// What waits for the agent.
    pub(super) async fn read_waiting(&self) -> Result<Vec<Entry>, Failed> {
        let waiting = self.http.get::<Data<Vec<Any>>>(&self.path("inbox")).await?;
        let waiting = known::<Waiting>(waiting.data);
        Ok(waiting.filter_map(|one| one.item.entry(&one.id)).collect())
    }

    /// One message.
    pub(super) async fn read_message(&self, id: &str) -> Result<Vec<Entry>, Failed> {
        let path = self.path(&format!("message/{}", segment(id)));
        match self.http.get::<Data<Message>>(&path).await {
            Ok(message) => Ok(message.data.entries()),
            Err(Failed::TooLarge) => Ok(vec![too_large(id)]),
            Err(Failed::Refused { .. } | Failed::Unreadable) => Ok(Vec::new()),
            Err(failed) => Err(failed),
        }
    }

    /// The newest messages, without one that is still written: what comes of
    /// that is said in the stream.
    pub(super) async fn read_newest(&self) -> Result<Vec<Entry>, Failed> {
        let path = self.path(&format!("message?order=desc&limit={PAGE}"));
        let page = self.http.get::<Page>(&path).await?;
        let mut said = Said::default();
        for message in known::<Message>(page.data).filter(|message| !message.is_open()) {
            said.take(message);
        }
        Ok(said.entries())
    }

    /// As many messages as a talk shows, page by page from the newest.
    pub(super) async fn read_messages(&self, revert: Option<&Revert>) -> Result<Said, Failed> {
        let mut said = Said::default();
        let mut hidden = revert.map(|revert| revert.message.as_str());
        let mut from = "order=desc".to_owned();
        let mut most = PAGE;
        for _ in 0..MAX_PAGES {
            let path = self.path(&format!("message?{from}&limit={most}"));
            let page = match self.http.get::<Page>(&path).await {
                Err(Failed::TooLarge) if most > 1 => {
                    most /= 4;
                    continue;
                }
                Err(Failed::TooLarge) => {
                    said.newest.push(vec![too_large("too-large")]);
                    said.older = true;
                    return Ok(said);
                }
                page => page?,
            };
            for message in known::<Message>(page.data) {
                if let Some(first) = hidden {
                    hidden = Some(first).filter(|first| !message.is(first));
                } else {
                    said.take(message);
                }
            }
            let Some(next) = page.cursor.next else {
                return Ok(said);
            };
            if said.is_full() {
                break;
            }
            from = format!("cursor={}", segment(&next));
        }
        said.older = true;
        Ok(said)
    }
}

impl Item {
    /// It as an entry that waits, when a person is to see it.
    pub(super) fn entry(self, id: &str) -> Option<Entry> {
        match self {
            Self::User(prompt) => Some(prompt.entry(id, true)),
            Self::Synthetic(notice) => notice.entry(id, true),
            Self::Compaction(_) | Self::Move(_) => None,
        }
    }
}

fn too_large(id: &str) -> Entry {
    Entry {
        truncated: true,
        ..system(id, "A message here is too large to be shown")
    }
}
