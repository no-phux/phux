//! What a share remembers, and what each method does.

use std::collections::{HashMap, VecDeque};
use std::time::{SystemTime, UNIX_EPOCH};

use phux_core::block::{Attribution, Evidence, Opaque, Open, Party};
use phux_core::{OperationId, PrincipalId};
use phux_resource::creator::{Body, Call, MAX_SNAPSHOT_BYTES, NewSnapshot, REMEMBER_MS};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::table::table;
use crate::changes::{Feed, Mine, Said};
use crate::declare::{MARKDOWN, PNG, TEXT, named};
use crate::folder::{Folder, No, Result};
use crate::words::{
    self, Done, EDIT, Edit, GREP, JSON, LIST, MOVE, Move, News, READ, REMOVE, RESTORE, Remove,
    WITH_BYTES, WRITE, Write,
};
use crate::{grep, trash};

/// The most bytes of all files, for anything more to be written.
const MOST_IN_ALL: u64 = 10 * 1024 * 1024 * 1024;
/// How much one guest may write in [`WINDOW_MS`].
const MOST_AT_ONCE: u64 = 32 * 1024 * 1024;
const WINDOW_MS: u64 = 10_000;
/// The most operations whose answers are remembered.
const MOST_REMEMBERED: usize = 4096;

fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |now| u64::try_from(now.as_millis()).unwrap_or(u64::MAX))
}

pub(crate) fn json(value: &impl Serialize) -> Result<Opaque> {
    let bytes = serde_json::to_vec(value).map_err(|why| No::new(why.to_string()))?;
    Ok(opaque(JSON, bytes))
}

fn opaque(format: &str, bytes: Vec<u8>) -> Opaque {
    Opaque {
        format: format.into(),
        bytes: bytes.into(),
    }
}

fn formatted<'a>(args: &'a Opaque, format: &str) -> Result<&'a [u8]> {
    if *args.format == *format {
        return Ok(&args.bytes);
    }
    Err(No::new(format!("its arguments are {format}")))
}

pub(crate) fn args<T: DeserializeOwned>(args: &Opaque) -> Result<T> {
    let bytes = formatted(args, JSON)?;
    serde_json::from_slice(bytes).map_err(|why| No::new(why.to_string()))
}

/// Whether this is the owner at this computer.
pub(crate) fn is_owner(from: &Attribution) -> bool {
    let owner = Party::Principal(Open::Known(PrincipalId::Owner));
    from.party == Open::Known(owner) && from.evidence == Open::Known(Evidence::Issued)
}

/// Who that is, as the owner reads it.
fn who(from: &Attribution) -> String {
    if let Some(label) = &from.label {
        return label.clone();
    }
    match &from.party {
        Open::Known(Party::Principal(Open::Known(PrincipalId::Owner))) => "owner".to_owned(),
        Open::Known(Party::Principal(Open::Known(PrincipalId::Credential(id)))) => id.clone(),
        Open::Known(Party::Block(block)) => format!("block {}", block.block),
        _ => "unknown".to_owned(),
    }
}

/// What only reads.
pub(crate) fn read(folder: &Folder, call: &Call) -> Result<Opaque> {
    let path = || args::<words::Path>(&call.args).map(|ask| ask.path);
    match call.method.as_str() {
        LIST => json(&folder.list(&path()?)?),
        READ => {
            let (version, bytes) = folder.read(&path()?)?;
            let answer = words::with_bytes(&version, &bytes);
            let answer = answer.map_err(|why| No::new(why.to_string()))?;
            Ok(opaque(WITH_BYTES, answer))
        }
        GREP => json(&grep::grep(folder, &args(&call.args)?)?),
        other => Err(No::new(format!("no method {other}"))),
    }
}

/// What is asked and by whom, so that a name for one request is no name for
/// another.
fn digest(call: &Call) -> Result<String> {
    let party = json(&call.from.party)?;
    let mut hash = Sha256::new();
    for part in [
        call.method.as_str().as_bytes(),
        &party.bytes,
        &call.args.bytes,
    ] {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    Ok(hex::encode(hash.finalize()))
}

/// A change that somebody asks for.
#[derive(Debug)]
pub(crate) struct Asked {
    what: Ask,
    operation: OperationId,
    request: String,
    by: String,
    is_owner: bool,
}

#[derive(Debug)]
enum Ask {
    Write(Write, Vec<u8>),
    Edit(Edit),
    Move(Move),
    Remove(Remove),
    Restore(String),
}

impl Asked {
    pub(crate) fn new(call: &Call) -> Result<Self> {
        let asked = &call.args;
        let what = match call.method.as_str() {
            WRITE => {
                let (ask, bytes) = words::split_bytes(formatted(asked, WITH_BYTES)?).map_err(No)?;
                Ask::Write(ask, bytes.to_vec())
            }
            EDIT => Ask::Edit(args(asked)?),
            MOVE => Ask::Move(args(asked)?),
            REMOVE => Ask::Remove(args(asked)?),
            RESTORE => Ask::Restore(args::<words::Path>(asked)?.path),
            other => return Err(No::new(format!("no method {other}"))),
        };
        let operation = call.operation;
        Ok(Self {
            what,
            operation: operation.ok_or_else(|| No::new("it does more than read"))?,
            request: digest(call)?,
            by: who(&call.from),
            is_owner: is_owner(&call.from),
        })
    }
}

impl Ask {
    /// The files that it is about.
    fn paths(&self) -> [&str; 2] {
        match self {
            Self::Write(Write { path, .. }, _)
            | Self::Edit(Edit { path, .. })
            | Self::Remove(Remove { path, .. })
            | Self::Restore(path) => [path, path],
            Self::Move(ask) => [&ask.from, &ask.to],
        }
    }

    /// How many bytes it writes.
    const fn bytes(&self) -> u64 {
        match self {
            Self::Write(_, bytes) => bytes.len() as u64,
            Self::Edit(ask) => ask.new.len() as u64,
            _ => 0,
        }
    }

    fn run(&self, folder: &Folder, now: u64) -> Result<Done> {
        match self {
            Self::Write(ask, bytes) => folder.write(&folder.path(&ask.path)?, &ask.base, bytes),
            Self::Edit(ask) => folder.edit(ask),
            Self::Move(ask) => folder.rename(ask),
            Self::Remove(ask) => {
                let path = folder.path(&ask.path)?;
                if let Some(differs) = folder.differs(&path, &ask.base)? {
                    return Ok(differs);
                }
                trash::put(folder, &path, trash::Room::default(), now)?;
                Ok(Done::Done(None))
            }
            Self::Restore(path) => {
                trash::restore(folder, &folder.path(path)?, now)?;
                Ok(Done::Done(folder.read(path).ok().map(|(it, _)| it)))
            }
        }
    }
}

/// An operation that is over.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Finished {
    operation: OperationId,
    /// See [`digest`].
    request: String,
    at: u64,
    done: Done,
}

/// What goes on in the next server.
#[derive(Debug, Serialize, Deserialize)]
struct Kept {
    said: Said,
    finished: VecDeque<Finished>,
}

/// See the [module](self).
#[derive(Debug)]
pub(crate) struct State {
    feed: Feed,
    finished: VecDeque<Finished>,
    /// What each guest wrote, since when.
    wrote: HashMap<String, (u64, u64)>,
    /// The last change that was drawn.
    drawn: Option<u64>,
}

impl State {
    pub(crate) fn new(folder: &Folder, carried: Option<&Opaque>) -> Result<Self> {
        let kept = carried.map(args::<Kept>).transpose()?;
        let (said, finished) = kept.map(|kept| (kept.said, kept.finished)).unzip();
        Ok(Self {
            feed: Feed::new(folder, said, now()),
            finished: finished.unwrap_or_default(),
            wrote: HashMap::new(),
            drawn: None,
        })
    }

    pub(crate) fn write(&self) -> Result<Opaque> {
        json(&Kept {
            said: self.feed.said(),
            finished: self.finished.clone(),
        })
    }

    pub(crate) const fn last(&self) -> u64 {
        self.feed.last()
    }

    pub(crate) fn since(&self, after: u64, is_owner: bool) -> News {
        self.feed.since(after, is_owner)
    }

    /// See what others did. Whether there is anything.
    pub(crate) fn look(&mut self, folder: &Folder) -> bool {
        self.feed.look(folder, None, now())
    }

    pub(crate) fn change(&mut self, folder: &Folder, asked: &Asked) -> Result<Opaque> {
        let now = now();
        let had = self.finished.iter();
        if let Some(had) = had.rev().find(|one| one.operation == asked.operation) {
            if had.request != asked.request {
                return Err(No::new(
                    "nothing was done: this idempotency key was used for another request, or by \
                     somebody else",
                ));
            }
            return json(&had.done);
        }
        // What others did before this was not done by this one.
        self.feed.look(folder, None, now);
        self.has_room(asked, now)?;
        let done = asked.what.run(folder, now)?;
        if let Done::Done(version) = &done {
            let mine = Mine {
                paths: asked.what.paths(),
                version: version.clone(),
                by: &asked.by,
            };
            self.feed.look(folder, Some(&mine), now);
        }
        let is_kept = |one: &Finished| one.at.saturating_add(REMEMBER_MS) > now;
        while self.finished.len() >= MOST_REMEMBERED
            || self.finished.front().is_some_and(|one| !is_kept(one))
        {
            self.finished.pop_front();
        }
        self.finished.push_back(Finished {
            operation: asked.operation,
            request: asked.request.clone(),
            at: now,
            done: done.clone(),
        });
        json(&done)
    }

    fn has_room(&mut self, asked: &Asked, now: u64) -> Result<()> {
        let bytes = asked.what.bytes();
        if bytes == 0 {
            return Ok(());
        }
        if self.feed.bytes().saturating_add(bytes) > MOST_IN_ALL {
            return Err(No::new(
                "the folder has more than 10 GiB, so nothing is added",
            ));
        }
        if asked.is_owner {
            return Ok(());
        }
        self.wrote
            .retain(|_, (since, _)| since.saturating_add(WINDOW_MS) > now);
        let (_, wrote) = self.wrote.entry(asked.by.clone()).or_insert((now, 0));
        if wrote.saturating_add(bytes) > MOST_AT_ONCE {
            return Err(No::new("that is over 32 MiB in 10 seconds; wait a little"));
        }
        *wrote += bytes;
        Ok(())
    }

    pub(crate) fn is_undrawn(&self) -> bool {
        self.drawn != Some(self.feed.last())
    }

    /// The names of the files, or the one file.
    pub(crate) fn draw(&mut self, folder: &Folder) -> NewSnapshot {
        self.drawn = Some(self.feed.last());
        let names = || {
            let files = self.feed.files().iter();
            let files = files.map(|(path, stamp)| (path.as_str(), stamp.size));
            (MARKDOWN, table(files).into_bytes())
        };
        let (format, body) = folder.only().map_or_else(names, |only| {
            let read = folder.read(only).map(|(_, bytes)| file(only, bytes));
            read.unwrap_or_else(|No(why)| (TEXT, why.into_bytes()))
        });
        NewSnapshot {
            format: named(format),
            size: None,
            body: Body::from(body),
        }
    }
}

/// How a file is shown. HTML and the like are text: what is in a share is not
/// to be trusted.
fn file(name: &str, bytes: Vec<u8>) -> (&'static str, Vec<u8>) {
    if bytes.len() > MAX_SNAPSHOT_BYTES {
        return (TEXT, format!("{name} is too large to show").into_bytes());
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return (PNG, bytes);
    }
    if std::str::from_utf8(&bytes).is_err() || bytes.contains(&0) {
        return (
            TEXT,
            format!("{name} is neither text nor a PNG").into_bytes(),
        );
    }
    let extension = std::path::Path::new(name).extension();
    let is_markdown = extension.is_some_and(|it| it.eq_ignore_ascii_case("md"));
    (if is_markdown { MARKDOWN } else { TEXT }, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    type Tested<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

    fn asks(operation: u8, by: PrincipalId, text: &str) -> Tested<Asked> {
        let ask = Write {
            path: "a.md".to_owned(),
            base: words::Base::Any,
        };
        let args = words::with_bytes(&ask, text.as_bytes())?;
        let call = Call {
            method: named(WRITE),
            args: opaque(WITH_BYTES, args),
            from: Attribution {
                party: Open::Known(Party::Principal(Open::Known(by))),
                evidence: Open::Known(Evidence::Issued),
                label: None,
            },
            names: None,
            operation: Some(OperationId::from_bytes([operation; 16])),
            within_ms: 1000,
        };
        Ok(Asked::new(&call)?)
    }

    #[test]
    fn a_name_for_one_request_is_none_for_another() -> Tested {
        let home = crate::tests::place()?;
        let notes = home.path().join("notes");
        std::fs::create_dir(&notes)?;
        let file = notes.join("a.md");
        let text = || std::fs::read_to_string(&file);
        let options = words::Options {
            folder: notes.to_str().ok_or("no text")?.to_owned(),
            only: None,
            leave_out: None,
        };
        let folder = Folder::open(&options, Some(home.path()))?;
        let mut state = State::new(&folder, None)?;
        let owner = || PrincipalId::Owner;
        let first = state.change(&folder, &asks(1, owner(), "one")?)?;
        std::fs::write(&file, "since")?;
        for _ in ["here", "in the next server"] {
            let again = state.change(&folder, &asks(1, owner(), "one")?)?;
            assert_eq!(again, first);
            let guest = PrincipalId::Credential("guest".to_owned());
            for other in [asks(1, owner(), "two")?, asks(1, guest, "one")?] {
                let No(why) = state.change(&folder, &other).err().ok_or("it was done")?;
                assert!(why.contains("another request"), "{why}");
            }
            assert_eq!(text()?, "since");
            state = State::new(&folder, Some(&state.write()?))?;
        }
        state.change(&folder, &asks(2, owner(), "two")?)?;
        assert_eq!(text()?, "two");
        Ok(())
    }
}
