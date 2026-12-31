//! How each record sits in its table: its key, the columns beside its text,
//! and what those columns can still say when the text is gone.

use phux_core::block::{ActsFor, Attribution, Kept, Open};
use phux_core::block::{
    Alias, Block, BlockKey, CreatorGeneration, CreatorName, Evidence, External, ExternalId, Extra,
    Facts, FlavorRef, Home, HostKey, OnEnd, Owed, Party, PendingClose, PendingStop, Reach, Record,
    Run, RunId, RunState, Session, Tab, read_row, write_row,
};
use phux_core::{Attrs, InstanceId, OperationId, Revision, SessionKey, SessionLifetime, Stamp};
use rusqlite::Transaction;
use rusqlite::types::Value;
use serde::Serialize;
use serde::de::DeserializeOwned;
use sha2::{Digest as _, Sha256};

use super::error::Error;
use super::table::{self, Cells, Def, Raw, Shape};

/// Added to a counter that was lost, so what is counted next can't repeat a
/// number someone may still hold.
pub(super) const PAST_ANY: u64 = 1 << 32;

pub(super) fn whole(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

pub(super) fn stamp(value: i64) -> Stamp {
    Stamp(u64::try_from(value).unwrap_or(0))
}

pub(super) fn integer(value: u64) -> Value {
    Value::Integer(whole(value))
}

pub(super) fn text_value(text: &str) -> Value {
    Value::Text(text.to_owned())
}

fn blob(bytes: &[u8; 16]) -> Value {
    Value::Blob(bytes.to_vec())
}

pub(super) fn key16(value: Option<&Value>) -> Option<[u8; 16]> {
    match value {
        Some(Value::Blob(bytes)) => bytes.as_slice().try_into().ok(),
        _ => None,
    }
}

pub(super) fn text(value: Option<&Value>) -> Option<&str> {
    match value {
        Some(Value::Text(text)) => Some(text),
        _ => None,
    }
}

pub(super) const fn number(value: Option<&Value>) -> Option<i64> {
    match value {
        Some(Value::Integer(number)) => Some(*number),
        _ => None,
    }
}

/// A record kept as text beside a few columns, which repeat what the text
/// says.
pub(super) trait Row: Serialize + DeserializeOwned + Clone + PartialEq {
    const DEF: &'static Def;

    fn name(&self) -> Record;

    /// What goes in every column but the last, which is the text.
    fn columns(&self) -> Vec<Value>;

    /// The most that can be told from the columns alone. `None` when that is
    /// too little to act on.
    fn stand_in(columns: &[Value], now: Stamp) -> Option<Self>;
}

/// What a stored row turned out to be.
pub(super) enum Judged<'s, T> {
    Whole(T),
    /// It was damaged, and these columns are what it was, beyond doubt.
    Mended(T, Cells<'s>, String),
    Damaged(String),
}

/// Read one row. Its text is believed only when the checksum vouches for it.
pub(super) fn judge<'s, T: Row>(raw: &Raw<'s>) -> Judged<'s, T> {
    let text = raw
        .cells
        .iter()
        .find(|(name, _)| Some(name) == T::DEF.columns.last());
    let read = match text {
        Some((_, Value::Text(text))) => read_row::<T>(text).map_err(|error| error.to_string()),
        _ => Err("it has no text".to_owned()),
    };
    let row = match read {
        Ok(row) => row,
        Err(why) => return Judged::Damaged(why),
    };
    let says = row.columns();
    let differs = says
        .iter()
        .zip(raw.beside_text())
        .position(|(a, b)| *a != b);
    let column = differs.and_then(|at| T::DEF.columns.get(at));
    match (raw.is_whole(), column) {
        (true, None) => Judged::Whole(row),
        (true, Some(column)) => Judged::Damaged(format!("its {column} column says something else")),
        (false, column) => {
            let cells = raw.with(says);
            if !raw.was(&cells) {
                return Judged::Damaged("it does not match its checksum".to_owned());
            }
            let what = column.map_or_else(
                || "its checksum was damaged".to_owned(),
                |column| format!("its {column} column was damaged"),
            );
            Judged::Mended(row, cells, format!("{what}, and is put right"))
        }
    }
}

/// Write one row, in place of any with its key.
pub(super) fn put<T: Row>(tx: &Transaction<'_>, shape: &Shape, row: &T) -> Result<(), Error> {
    let mut values = row.columns();
    values.push(Value::Text(write_row(row)?));
    shape.put(tx, T::DEF, values)
}

pub(super) fn session_key(key: SessionKey) -> [Value; 1] {
    [blob(key.as_bytes())]
}

pub(super) fn tab_key(key: phux_core::block::TabKey) -> [Value; 1] {
    [blob(key.as_bytes())]
}

pub(super) fn block_key(key: BlockKey) -> [Value; 1] {
    [blob(key.as_bytes())]
}

pub(super) fn close_key(key: OperationId) -> [Value; 1] {
    [blob(key.as_bytes())]
}

pub(super) fn owed_key(host: HostKey, block: BlockKey) -> [Value; 2] {
    [blob(host.as_bytes()), blob(block.as_bytes())]
}

pub(super) fn external_key(creator: &CreatorName, id: &ExternalId) -> [Value; 2] {
    [creator.as_str(), id.as_str()].map(|name| Value::Text(name.to_owned()))
}

pub(super) fn run_key(block: BlockKey, run: RunId) -> [Value; 2] {
    [blob(block.as_bytes()), Value::Integer(whole(run.get()))]
}

const fn state(state: RunState) -> &'static str {
    match state {
        RunState::Starting => "starting",
        RunState::Running => "running",
        RunState::Stopping => "stopping",
        RunState::Ended => "ended",
        RunState::Failed => "failed",
        RunState::Lost => "lost",
    }
}

impl Row for Session {
    const DEF: &'static Def = table::SESSIONS;

    fn name(&self) -> Record {
        Record::Session(self.key)
    }

    fn columns(&self) -> Vec<Value> {
        vec![
            blob(self.key.as_bytes()),
            Value::Text(self.name.clone()),
            Value::Integer(whole(self.revision.get())),
        ]
    }

    fn stand_in(columns: &[Value], now: Stamp) -> Option<Self> {
        let key = SessionKey::from_bytes(key16(columns.first())?);
        let mut session = plain_session(key, now);
        if let Some(name) = text(columns.get(1)) {
            name.clone_into(&mut session.name);
        }
        Some(session)
    }
}

/// A session of which only the key is known. It stays when empty: whether it
/// should was in the text.
pub(super) fn plain_session(key: SessionKey, now: Stamp) -> Session {
    Session {
        key,
        name: format!("recovered {key}"),
        lifetime: SessionLifetime::Persistent,
        awaiting: false,
        place: None,
        notices: Open::default(),
        tabs: Vec::new(),
        view: PAST_ANY,
        attrs: Attrs::default().into(),
        created: now,
        needs: std::collections::BTreeSet::new(),
        revision: Revision(PAST_ANY),
        extra: Extra::new(),
    }
}

impl Row for Tab {
    const DEF: &'static Def = table::TABS;

    fn name(&self) -> Record {
        Record::Tab(self.key)
    }

    fn columns(&self) -> Vec<Value> {
        vec![
            blob(self.key.as_bytes()),
            blob(self.session.as_bytes()),
            Value::Integer(whole(self.revision.get())),
        ]
    }

    /// The layout was in the text, and a tab is its layout. Its blocks lose
    /// their place and nothing else.
    fn stand_in(_: &[Value], _: Stamp) -> Option<Self> {
        None
    }
}

impl Row for Block {
    const DEF: &'static Def = table::BLOCKS;

    fn name(&self) -> Record {
        Record::Block(self.key)
    }

    fn columns(&self) -> Vec<Value> {
        let run = self.run.as_ref();
        vec![
            blob(self.key.as_bytes()),
            Value::Integer(i64::from(self.alias.0)),
            blob(self.session.as_bytes()),
            Value::Text(self.made_by.creator.as_str().to_owned()),
            Value::Text(self.made_by.flavor.as_str().to_owned()),
            run.map_or(Value::Null, |run| Value::Text(state(run.state).to_owned())),
            Value::Integer(whole(self.revision.get())),
        ]
    }

    /// It keeps its key, number, session and spot, so nothing around it
    /// breaks, and a person sees which one was damaged. What it ran, who
    /// opened it and its name are gone. A run it had is lost, not over, and
    /// has a number no later run repeats.
    fn stand_in(columns: &[Value], now: Stamp) -> Option<Self> {
        let made_by = FlavorRef {
            creator: text(columns.get(3))?.parse().ok()?,
            flavor: text(columns.get(4))?.parse().ok()?,
            from: None,
            base: None,
        };
        let nobody = Attribution {
            party: Party::Unknown.into(),
            evidence: Evidence::Unconfirmed.into(),
            label: None,
        };
        Some(Self {
            key: BlockKey::from_bytes(key16(columns.first())?),
            alias: Alias(u32::try_from(number(columns.get(1))?).ok()?),
            session: SessionKey::from_bytes(key16(columns.get(2))?),
            home: Home::Here,
            borrowed: false,
            facts: Facts::UNSEEN.into(),
            made_by: made_by.into(),
            name: None,
            tags: std::collections::BTreeSet::new(),
            notices: Open::default(),
            detached: None,
            bound_to: None,
            runs_in: None,
            started_by: nobody.into(),
            chosen: Kept::default(),
            acts_for: ActsFor::Unknown.into(),
            reach: Reach::OwnerOnly,
            created: now,
            on_end: OnEnd::Keep,
            run: text(columns.get(5)).map(|_| lost_run(now).into()),
            external: None,
            needs: std::collections::BTreeSet::new(),
            revision: Revision(PAST_ANY),
            extra: Extra::new(),
        })
    }
}

const fn lost_run(now: Stamp) -> Run {
    Run {
        id: RunId(PAST_ANY),
        server: InstanceId::from_bytes([0; 16]),
        generation: CreatorGeneration(0),
        state: RunState::Lost,
        started: now,
        ended: None,
        outcome: None,
        proc: None,
        stop: None,
        why: None,
    }
}

impl Row for PendingClose {
    const DEF: &'static Def = table::CLOSES;

    fn name(&self) -> Record {
        Record::Close(self.close)
    }

    fn columns(&self) -> Vec<Value> {
        vec![
            blob(self.close.as_bytes()),
            Value::Integer(whole(self.asked.as_millis())),
            Value::Integer(whole(self.until.as_millis())),
        ]
    }

    /// What it closes was in the text. Nothing closes, which is the safe
    /// side.
    fn stand_in(_: &[Value], _: Stamp) -> Option<Self> {
        None
    }
}

impl Row for Owed {
    const DEF: &'static Def = table::OWED;

    fn name(&self) -> Record {
        Record::Owed {
            host: self.host,
            block: self.block,
        }
    }

    fn columns(&self) -> Vec<Value> {
        owed_key(self.host, self.block).to_vec()
    }

    /// Still owed, under a request id made from the two keys: the host
    /// confirms whichever one it is told.
    fn stand_in(columns: &[Value], now: Stamp) -> Option<Self> {
        let host = key16(columns.first())?;
        let block = key16(columns.get(1))?;
        let hash = Sha256::new()
            .chain_update(b"owed")
            .chain_update(host)
            .chain_update(block);
        let mut close = [0; 16];
        close.copy_from_slice(hash.finalize().get(..16)?);
        Some(Self {
            host: HostKey::from_bytes(host),
            block: BlockKey::from_bytes(block),
            close: OperationId::from_bytes(close),
            since: now,
            force: false,
            extra: Extra::new(),
        })
    }
}

impl Row for PendingStop {
    const DEF: &'static Def = table::STOPS;

    fn name(&self) -> Record {
        Record::Stop {
            block: self.block,
            run: self.run.id,
        }
    }

    fn columns(&self) -> Vec<Value> {
        run_key(self.block, self.run.id).to_vec()
    }

    /// Who runs it was in the text, so nobody can be told.
    fn stand_in(_: &[Value], _: Stamp) -> Option<Self> {
        None
    }
}

impl Row for External {
    const DEF: &'static Def = table::EXTERNALS;

    fn name(&self) -> Record {
        Record::External {
            creator: self.creator.clone(),
            id: self.id.clone(),
        }
    }

    fn columns(&self) -> Vec<Value> {
        let closed = self.closed.map(|at| Value::Integer(whole(at.as_millis())));
        vec![
            Value::Text(self.creator.as_str().to_owned()),
            Value::Text(self.id.as_str().to_owned()),
            blob(self.block.as_bytes()),
            closed.unwrap_or(Value::Null),
        ]
    }

    /// Everything but the two counters, which skip far ahead. What a person
    /// chose was in the text: it is kept to the owner, and never forgotten.
    fn stand_in(columns: &[Value], _: Stamp) -> Option<Self> {
        Some(Self {
            creator: text(columns.first())?.parse::<CreatorName>().ok()?,
            id: text(columns.get(1))?.parse::<ExternalId>().ok()?,
            block: BlockKey::from_bytes(key16(columns.get(2))?),
            closed: number(columns.get(3)).map(stamp),
            last_run: Some(RunId(PAST_ANY)),
            last_revision: Some(Revision(PAST_ANY)),
            left: None,
            unshared: false,
            reach: Some(Reach::OwnerOnly),
            given: true,
            extra: Extra::new(),
        })
    }
}
