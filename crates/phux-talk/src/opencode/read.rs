//! What `OpenCode` has of a session at one moment.

use std::collections::BTreeMap;

use phux_protocol::v2::talk::{Entry, MAX_CUT_BYTES, MAX_ENTRIES};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::value::RawValue;

use super::Shared;
use super::asks::Form;
use super::event::Item;
use super::http::{Failed, segment};
use super::message::{Message, Model, system};
use super::permission::{Around, Called, Permission, Source};

/// Messages that are asked for at a time.
pub(super) const PAGE: usize = 20;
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
    location: Option<Location>,
}

/// Where it works.
#[derive(Debug, Deserialize)]
struct Location {
    directory: String,
}

/// The parts of a message, of which only one is looked for.
#[derive(Debug, Deserialize)]
struct Parts {
    #[serde(default)]
    content: Vec<Any>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
enum Part {
    Tool(Called),
    #[serde(other)]
    Other,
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

    /// Nothing before it can be read. It has the same name each time, so that
    /// what is newer is found to follow it.
    fn stops_at_a_large_one(&mut self) {
        self.newest.push(vec![too_large("too-large")]);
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
        read.inspect_err(|error: &serde_json::Error| {
            // Its own text has what was there instead: a part of the talk.
            let (kind, line, column) = (error.classify(), error.line(), error.column());
            tracing::debug!(?kind, line, column, "something of OpenCode reads otherwise");
        })
        .ok()
    })
}

/// Nothing, when `OpenCode` answers but not with that.
fn if_there<T>(read: Result<T, Failed>) -> Result<Option<T>, Failed> {
    match read {
        Ok(read) => Ok(Some(read)),
        Err(Failed::Refused { .. } | Failed::Unreadable | Failed::TooLarge) => Ok(None),
        Err(failed) => Err(failed),
    }
}

impl Shared {
    fn path(&self, what: &str) -> String {
        format!("/session/{}/{what}", segment(&self.root))
    }

    /// What this session may not do now without a yes.
    pub(super) async fn permissions(&self, session: &str) -> Result<Vec<Permission>, Failed> {
        let path = format!("/session/{}/permission", segment(session));
        let permissions = self.http.get::<Data<Vec<Any>>>(&path).await?;
        Ok(known(permissions.data).collect())
    }

    /// What it takes beside `asked` to show that whole.
    pub(super) async fn around(&self, asked: &Permission) -> Result<Around, Failed> {
        let session = format!("/session/{}", segment(&asked.session));
        let mut around = Around::default();
        if let Some(Source::Tool { message, id }) = asked.source() {
            let path = format!("{session}/message/{}", segment(&message));
            let parts = if_there(self.http.get::<Data<Parts>>(&path).await)?;
            let parts = known::<Part>(parts.map_or_default(|parts| parts.data.content));
            let mut calls = parts.filter_map(|part| match part {
                Part::Tool(called) => Some(called),
                Part::Other => None,
            });
            around.called = calls.find(|called| called.id == id);
        }
        if asked.is_shell() {
            let found = if_there(self.http.get::<Data<Session>>(&session).await)?;
            let location = found.and_then(|found| found.data.location);
            around.directory = location.map(|location| location.directory);
        }
        Ok(around)
    }

    /// What this session of the talk asks now.
    pub(super) async fn read_asks(&self, session: &str) -> Result<(), Failed> {
        let mut permissions = Vec::new();
        for permission in self.permissions(session).await? {
            let around = self.around(&permission).await?;
            permissions.push((permission, around));
        }
        let path = format!("/session/{}/form", segment(session));
        let forms = self.http.get::<Data<Vec<Any>>>(&path).await?;
        // At once: somebody may answer one of them meanwhile.
        let mut asks = self.asks.borrow_mut();
        asks.remove_of(session);
        for (permission, around) in permissions {
            asks.permission(permission, around, session != self.root);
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

    /// A page of messages, with fewer of them as long as it is too large.
    /// `None` when one alone is.
    async fn page(&self, from: &str) -> Result<Option<Page>, Failed> {
        loop {
            let most = self.page.get();
            let path = self.path(&format!("message?{from}&limit={most}"));
            match self.http.get::<Page>(&path).await {
                Err(Failed::TooLarge) if most > 1 => self.page.set(most / 4),
                Err(Failed::TooLarge) => return Ok(None),
                page => return page.map(Some),
            }
        }
    }

    /// The newest messages, without one that is still written: what comes of
    /// that is said in the stream.
    pub(super) async fn read_newest(&self) -> Result<Vec<Entry>, Failed> {
        let mut said = Said::default();
        let mut from = "order=desc".to_owned();
        let mut count = 0;
        loop {
            let Some(page) = self.page(&from).await? else {
                said.stops_at_a_large_one();
                break;
            };
            count += page.data.len();
            for message in known::<Message>(page.data).filter(|message| !message.is_open()) {
                said.take(message);
            }
            match page.cursor.next {
                Some(next) if count < PAGE => from = format!("cursor={}", segment(&next)),
                _ => break,
            }
        }
        Ok(said.entries())
    }

    /// As many messages as a talk shows, page by page from the newest.
    pub(super) async fn read_messages(&self, revert: Option<&Revert>) -> Result<Said, Failed> {
        let mut said = Said::default();
        let mut hidden = revert.map(|revert| revert.message.as_str());
        let mut from = "order=desc".to_owned();
        // What was too large may be further back by now.
        self.page.set(PAGE);
        for _ in 0..MAX_PAGES {
            let Some(page) = self.page(&from).await? else {
                said.stops_at_a_large_one();
                break;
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

#[cfg(test)]
mod tests {
    use std::fs::{File, read_to_string};
    use std::sync::Arc;

    use tempfile::tempdir;
    use tracing::Level;
    use tracing::subscriber::with_default;

    use super::*;
    use crate::Tested;

    /// A log is kept, and what was said is not to be in it.
    #[test]
    fn a_message_that_reads_otherwise_is_not_in_the_log() -> Tested {
        let dir = tempdir()?;
        let log = dir.path().join("log");
        let writes = tracing_subscriber::fmt().with_max_level(Level::DEBUG);
        let writes = writes.with_writer(Arc::new(File::create(&log)?)).finish();
        let message = r#"[{ "id": "msg_1", "type": "shell", "command": "env",
            "status": "exited", "output": "TOKEN=hunter2" }]"#;
        let messages: Vec<Any> = serde_json::from_str(message)?;
        let count = with_default(writes, || known::<Message>(messages).count());
        assert_eq!(count, 0);
        let log = read_to_string(log)?;
        assert!(
            log.contains("reads otherwise") && log.contains("Data"),
            "{log}"
        );
        assert!(!log.contains("hunter2"), "{log}");
        Ok(())
    }
}
