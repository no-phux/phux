//! The ordered append-only event log: dense sequences, bounded reads, and the
//! one complete record each event carries.
//!
//! `seq` is `INTEGER PRIMARY KEY AUTOINCREMENT`, so sequences are dense,
//! strictly increasing, and never reused after pruning. Each event carries
//! one complete [`EventPayload`] record: an event copy is exactly the new
//! state of one object at one revision.

use rusqlite::{Connection, Transaction, params};

use crate::command::{ObjectKind, ObjectRef};
use crate::error::Error;
use crate::id::{EventCut, EventId, EventSequence, ObjectRevision, OperationId, Principal};
use crate::projection::EventPayload;
use crate::schema::{sql_int, sql_u64};

/// Hard cap on events returned by one ranged read.
pub const MAX_EVENT_PAGE: usize = 1024;

/// Closed event kinds (spec §7 `EventKind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    /// An objective record changed (code 1).
    ObjectiveChanged,
    /// A run record changed (code 2).
    RunChanged,
    /// A work session record changed (code 3).
    WorkSessionChanged,
    /// A binding opened with an exact typed reference (code 4).
    BindingOpened,
    /// A binding ended (code 5).
    BindingEnded,
    /// An artifact revision was added (code 6).
    ArtifactRevisionAdded,
    /// A signal was raised (code 7).
    SignalRaised,
    /// A signal was acknowledged (code 8).
    SignalAcknowledged,
    /// A signal was suppressed (code 9).
    SignalSuppressed,
    /// A signal was resolved (code 10).
    SignalResolved,
    /// An operation record changed (code 11).
    OperationChanged,
    /// A terminal-source fact was admitted (code 12).
    SourceFactAdmitted,
    /// A terminal-source gap was recorded (code 13).
    SourceGap,
    /// Evidence was sealed (code 14).
    EvidenceSealed,
    /// The retention policy changed (store-local code `0x1000`).
    RetentionChanged,
}

impl EventKind {
    /// The stable `u16` code stored on the event row.
    #[must_use]
    pub const fn code(self) -> u16 {
        match self {
            Self::ObjectiveChanged => 1,
            Self::RunChanged => 2,
            Self::WorkSessionChanged => 3,
            Self::BindingOpened => 4,
            Self::BindingEnded => 5,
            Self::ArtifactRevisionAdded => 6,
            Self::SignalRaised => 7,
            Self::SignalAcknowledged => 8,
            Self::SignalSuppressed => 9,
            Self::SignalResolved => 10,
            Self::OperationChanged => 11,
            Self::SourceFactAdmitted => 12,
            Self::SourceGap => 13,
            Self::EvidenceSealed => 14,
            Self::RetentionChanged => 0x1000,
        }
    }

    /// Decode a stored code.
    ///
    /// # Errors
    ///
    /// [`Error::Corrupt`] for an unknown code.
    pub fn from_code(code: u16) -> Result<Self, Error> {
        match code {
            1 => Ok(Self::ObjectiveChanged),
            2 => Ok(Self::RunChanged),
            3 => Ok(Self::WorkSessionChanged),
            4 => Ok(Self::BindingOpened),
            5 => Ok(Self::BindingEnded),
            6 => Ok(Self::ArtifactRevisionAdded),
            7 => Ok(Self::SignalRaised),
            8 => Ok(Self::SignalAcknowledged),
            9 => Ok(Self::SignalSuppressed),
            10 => Ok(Self::SignalResolved),
            11 => Ok(Self::OperationChanged),
            12 => Ok(Self::SourceFactAdmitted),
            13 => Ok(Self::SourceGap),
            14 => Ok(Self::EvidenceSealed),
            0x1000 => Ok(Self::RetentionChanged),
            _ => Err(Error::Corrupt(format!("unknown event kind {code}"))),
        }
    }
}

/// One durable event.
#[allow(
    clippy::struct_field_names,
    reason = "event_id names the event identity in stored rows and on the wire"
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// Dense, strictly increasing position in this coordinator's log.
    pub sequence: EventSequence,
    /// Minted event identity, distinct from the sequence.
    pub event_id: EventId,
    /// Timestamp the command was admitted, seconds since the Unix epoch.
    pub timestamp: u64,
    /// Principal of the admitting operation.
    pub principal: Principal,
    /// Operation that appended the event.
    pub operation_id: OperationId,
    /// Closed event kind.
    pub kind: EventKind,
    /// The complete object record after this event.
    pub payload: EventPayload,
}

impl Event {
    /// The object this event names.
    #[must_use]
    pub fn object(&self) -> ObjectRef {
        self.payload.object_ref()
    }
}

/// Append one event and return it with its assigned sequence.
pub(crate) fn append(
    tx: &Transaction<'_>,
    now: u64,
    principal: Principal,
    operation_id: OperationId,
    kind: EventKind,
    payload: &EventPayload,
) -> Result<Event, Error> {
    let event_id = EventId::generate()?;
    let object = payload.object_ref();
    let revision = payload.revision();
    let json = serde_json::to_string(payload)?;
    let sequence: i64 = tx.query_row(
        "INSERT INTO event (
            event_id, ts, principal, operation_id, kind, object_kind, object_id,
            revision, schema, payload
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, ?9)
         RETURNING seq",
        params![
            event_id.as_bytes().as_slice(),
            sql_int(now)?,
            principal.as_bytes().as_slice(),
            operation_id.as_bytes().as_slice(),
            i64::from(kind.code()),
            i64::from(object.kind().code()),
            object.id_bytes().as_slice(),
            sql_int(revision.get())?,
            json,
        ],
        |row| row.get(0),
    )?;
    let sequence = EventSequence::new(sql_u64(sequence)?)?;
    Ok(Event {
        sequence,
        event_id,
        timestamp: now,
        principal,
        operation_id,
        kind,
        payload: payload.clone(),
    })
}

/// Read up to `limit` events strictly after `cut`, oldest first.
pub(crate) fn read_after(
    conn: &Connection,
    cut: EventCut,
    limit: usize,
) -> Result<Vec<Event>, Error> {
    let limit = i64::try_from(limit).map_err(|_| Error::Corrupt("page limit".to_owned()))?;
    let mut statement = conn.prepare(
        "SELECT seq, event_id, ts, principal, operation_id, kind, object_kind,
                object_id, revision, schema, payload
         FROM event WHERE seq > ?1 ORDER BY seq LIMIT ?2",
    )?;
    let rows = statement.query_map(params![sql_int(cut.get())?, limit], |row| {
        Ok(RawEvent {
            seq: row.get(0)?,
            event_id: row.get(1)?,
            ts: row.get(2)?,
            principal: row.get(3)?,
            operation_id: row.get(4)?,
            kind: row.get(5)?,
            object_kind: row.get(6)?,
            object_id: row.get(7)?,
            revision: row.get(8)?,
            schema: row.get(9)?,
            payload: row.get(10)?,
        })
    })?;
    let mut events = Vec::new();
    for row in rows {
        let raw = row?;
        events.push(decode(&raw)?);
    }
    Ok(events)
}

struct RawEvent {
    seq: i64,
    event_id: Vec<u8>,
    ts: i64,
    principal: Vec<u8>,
    operation_id: Vec<u8>,
    kind: i64,
    object_kind: i64,
    object_id: Vec<u8>,
    revision: i64,
    schema: i64,
    payload: String,
}

fn decode(row: &RawEvent) -> Result<Event, Error> {
    let sequence = EventSequence::new(sql_u64(row.seq)?)?;
    let event_id = EventId::from_slice(&row.event_id)?;
    let timestamp = sql_u64(row.ts)?;
    let principal = Principal::from_slice(&row.principal)?;
    let operation_id = OperationId::from_slice(&row.operation_id)?;
    let kind = EventKind::from_code(code_u16(row.kind, "event kind")?)?;
    let object_kind = ObjectKind::from_code(code_u16(row.object_kind, "object kind")?)?;
    let Ok(object_id) = <[u8; 16]>::try_from(row.object_id.as_slice()) else {
        return Err(Error::Corrupt("event object id is not 16 bytes".to_owned()));
    };
    let object = ObjectRef::new(object_kind, object_id)
        .map_err(|_| Error::Corrupt("event object id is all zeros".to_owned()))?;
    let revision = ObjectRevision::new(sql_u64(row.revision)?)?;
    if row.schema != 1 {
        return Err(Error::Corrupt(format!(
            "event schema {} is not 1",
            row.schema
        )));
    }
    let payload: EventPayload = serde_json::from_str(&row.payload)?;
    if payload.object_ref() != object || payload.revision() != revision {
        return Err(Error::Corrupt(
            "event columns disagree with its payload record".to_owned(),
        ));
    }
    Ok(Event {
        sequence,
        event_id,
        timestamp,
        principal,
        operation_id,
        kind,
        payload,
    })
}

fn code_u16(value: i64, field: &'static str) -> Result<u16, Error> {
    u16::try_from(sql_u64(value)?).map_err(|_| Error::Corrupt(format!("{field} exceeds u16")))
}
