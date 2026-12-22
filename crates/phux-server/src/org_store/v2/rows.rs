//! How each record sits in its table: its key, the columns beside its text,
//! and what those columns can still say when the text is gone.

use phux_core::block::{ActsFor, Attribution, Kept};
use phux_core::block::{
    Alias, Block, BlockKey, CreatorGeneration, CreatorName, Evidence, External, ExternalId, Extra,
    Facts, FlavorRef, Home, HostKey, OnEnd, Owed, Party, PendingClose, PendingStop, Reach, Record,
    Run, RunId, RunState, Session, Tab, read_row, write_row,
};
use phux_core::{Attrs, InstanceId, OperationId, Revision, SessionKey, SessionLifetime, Stamp};
use rusqlite::types::Value;
use rusqlite::{Transaction, params_from_iter};
use serde::Serialize;
use serde::de::DeserializeOwned;
use sha2::{Digest as _, Sha256};

use super::error::Error;

/// Added to a counter that was lost, so what is counted next can't repeat a
/// number someone may still hold.
const PAST_ANY: u64 = 1 << 32;

pub(super) fn whole(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

pub(super) fn stamp(value: i64) -> Stamp {
    Stamp(u64::try_from(value).unwrap_or(0))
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

fn text(value: Option<&Value>) -> Option<&str> {
    match value {
        Some(Value::Text(text)) => Some(text),
        _ => None,
    }
}

const fn number(value: Option<&Value>) -> Option<i64> {
    match value {
        Some(Value::Integer(number)) => Some(*number),
        _ => None,
    }
}

/// A record kept as text beside a few columns.
///
/// The columns repeat what the text says. A row whose two halves disagree was
/// not written by any build, so it is damage, as text that does not parse is.
pub(super) trait Row: Serialize + DeserializeOwned + Clone + PartialEq {
    const TABLE: &'static str;
    /// Every column but `record`, the `KEYS` that name the row first.
    const COLUMNS: &'static [&'static str];
    const KEYS: usize;

    fn name(&self) -> Record;

    /// What goes in [`Self::COLUMNS`].
    fn columns(&self) -> Vec<Value>;

    /// The most that can be told from the columns alone. `None` when that is
    /// too little to act on.
    fn stand_in(columns: &[Value], now: Stamp) -> Option<Self>;
}

/// Read one row's text, and hold it to its columns.
pub(super) fn read<T: Row>(
    record: &rusqlite::types::ValueRef<'_>,
    columns: &[Value],
) -> Result<T, String> {
    let text = record.as_str().map_err(|error| error.to_string())?;
    let row: T = read_row(text).map_err(|error| error.to_string())?;
    let said = row.columns();
    let differs = said.iter().zip(columns).position(|(a, b)| a != b);
    if let Some(column) = differs.and_then(|at| T::COLUMNS.get(at)) {
        return Err(format!("its {column} column says something else"));
    }
    Ok(row)
}

/// Write one row, in place of any with its key. A column this build does not
/// know keeps what it holds.
pub(super) fn put<T: Row>(tx: &Transaction<'_>, row: &T) -> Result<(), Error> {
    let (keys, rest) = T::COLUMNS.split_at(T::KEYS);
    let set: Vec<_> = rest.iter().chain(&["record"]).collect();
    let set: Vec<_> = set.iter().map(|c| format!("{c} = excluded.{c}")).collect();
    let holes = "?, ".repeat(T::COLUMNS.len());
    let sql = format!(
        "INSERT INTO {} ({}, record) VALUES ({holes}?)
         ON CONFLICT({}) DO UPDATE SET {}",
        T::TABLE,
        T::COLUMNS.join(", "),
        keys.join(", "),
        set.join(", "),
    );
    let mut values = row.columns();
    values.push(Value::Text(write_row(row)?));
    tx.prepare_cached(&sql)?.execute(params_from_iter(values))?;
    Ok(())
}

/// Remove the row that `keys` name.
pub(super) fn drop<T: Row>(tx: &Transaction<'_>, keys: &[Value]) -> Result<(), Error> {
    let sql = format!("DELETE FROM {} WHERE {}", T::TABLE, named::<T>());
    tx.prepare_cached(&sql)?.execute(params_from_iter(keys))?;
    Ok(())
}

/// The condition that picks a row by its keys.
pub(super) fn named<T: Row>() -> String {
    let keys = T::COLUMNS.iter().take(T::KEYS);
    let all: Vec<_> = keys.map(|key| format!("{key} = ?")).collect();
    all.join(" AND ")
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
    const TABLE: &'static str = "sessions";
    const COLUMNS: &'static [&'static str] = &["key", "name", "revision"];
    const KEYS: usize = 1;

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
    const TABLE: &'static str = "tabs";
    const COLUMNS: &'static [&'static str] = &["key", "session", "revision"];
    const KEYS: usize = 1;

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
    const TABLE: &'static str = "blocks";
    const COLUMNS: &'static [&'static str] = &[
        "key",
        "alias",
        "session",
        "creator",
        "flavor",
        "run_state",
        "revision",
    ];
    const KEYS: usize = 1;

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
    }
}

impl Row for PendingClose {
    const TABLE: &'static str = "closes";
    const COLUMNS: &'static [&'static str] = &["close", "asked", "until"];
    const KEYS: usize = 1;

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
    const TABLE: &'static str = "owed";
    const COLUMNS: &'static [&'static str] = &["host", "block"];
    const KEYS: usize = 2;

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
    const TABLE: &'static str = "stops";
    const COLUMNS: &'static [&'static str] = &["block", "run"];
    const KEYS: usize = 2;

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
    const TABLE: &'static str = "externals";
    const COLUMNS: &'static [&'static str] = &["creator", "external", "block", "closed"];
    const KEYS: usize = 2;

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

    /// Everything but the two counters, which skip far ahead.
    fn stand_in(columns: &[Value], _: Stamp) -> Option<Self> {
        Some(Self {
            creator: text(columns.first())?.parse::<CreatorName>().ok()?,
            id: text(columns.get(1))?.parse::<ExternalId>().ok()?,
            block: BlockKey::from_bytes(key16(columns.get(2))?),
            closed: number(columns.get(3)).map(stamp),
            last_run: Some(RunId(PAST_ANY)),
            last_revision: Some(Revision(PAST_ANY)),
            extra: Extra::new(),
        })
    }
}
