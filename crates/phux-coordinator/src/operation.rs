//! Durable operation identity: admission, replay, lookup, and retention.
//!
//! Operations are keyed by `(CoordinatorId, OperationId)`. Admission stores
//! the principal, the command digest, the operation kind, and `PENDING` in the
//! same immediate transaction that appends the command's events; the row is
//! finalized to `SUCCEEDED` with its stored result before that transaction
//! commits. A replay of the same principal and digest returns the stored
//! result and appends nothing. A different digest or principal is a conflict.
//!
//! Retention tombstones a final result before deleting it. A tombstone keeps
//! the command digest and final state, drops the result payload, and stays
//! while any object state the operation created still exists.

use rusqlite::{Connection, OptionalExtension as _, Transaction, params};
use serde::{Deserialize, Serialize};

use crate::command::{ObjectKind, ObjectRef, OperationDigest};
use crate::error::Error;
use crate::id::{AuthorityEpoch, EventCut, OperationId, Principal};
use crate::schema::{sql_int, sql_u64};

const STATE_PENDING: i64 = 0;
const STATE_SUCCEEDED: i64 = 1;

/// Durable lifecycle of one admitted operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationState {
    /// Admitted; its effects are not complete.
    Pending,
    /// Complete; the result payload is retained.
    Succeeded,
    /// The command was refused after admission. Not produced by this slice.
    Rejected,
    /// A delegated effect's outcome is unknown. Not produced by this slice.
    Indeterminate,
    /// The result payload expired; only the digest and final state remain.
    Tombstoned,
}

impl OperationState {
    /// Decode a stored state code.
    pub(crate) fn from_code(code: i64) -> Result<Self, Error> {
        match code {
            STATE_PENDING => Ok(Self::Pending),
            STATE_SUCCEEDED => Ok(Self::Succeeded),
            2 => Ok(Self::Rejected),
            3 => Ok(Self::Indeterminate),
            4 => Ok(Self::Tombstoned),
            _ => Err(Error::Corrupt(format!("unknown operation state {code}"))),
        }
    }

    const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Succeeded => "succeeded",
            Self::Rejected => "rejected",
            Self::Indeterminate => "indeterminate",
            Self::Tombstoned => "tombstoned",
        }
    }
}

/// The state a tombstone records for the result it replaced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinalState {
    /// The operation had succeeded.
    Succeeded,
    /// The operation had been rejected.
    Rejected,
    /// The operation had been indeterminate.
    Indeterminate,
}

impl FinalState {
    fn from_code(code: i64) -> Result<Self, Error> {
        match code {
            1 => Ok(Self::Succeeded),
            2 => Ok(Self::Rejected),
            3 => Ok(Self::Indeterminate),
            _ => Err(Error::Corrupt(format!("unknown final state {code}"))),
        }
    }
}

/// Result payload stored for a succeeded operation (spec §7 `ResultKind`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CommandResult {
    /// No result payload (`NONE`), for commands creating no object.
    None,
    /// The object the command created (`OBJECT_REF`).
    ObjectRef {
        /// Exact kind and id of the created object.
        object: ObjectRef,
    },
}

/// What an operation currently answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OperationOutcome {
    /// Admitted and not final yet.
    Pending,
    /// Final with its retained result.
    Succeeded {
        /// The stored result.
        result: CommandResult,
    },
    /// Final, pruned to a tombstone; the result payload is gone.
    Tombstoned {
        /// The state the operation was in before tombstoning.
        final_state: FinalState,
    },
}

/// The durable answer for one operation id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationResult {
    /// The operation id the caller sent.
    pub operation_id: OperationId,
    /// Canonical digest of the admitted command and preconditions.
    pub command_digest: OperationDigest,
    /// Current durable state.
    pub state: OperationState,
    /// Authority epoch that admitted it.
    pub admitted_epoch: AuthorityEpoch,
    /// Sequence of the operation's first event.
    pub admitted_sequence: EventCut,
    /// Sequence of the operation's last event.
    pub completed_sequence: EventCut,
    /// The outcome matching `state`.
    pub outcome: OperationOutcome,
}

/// A decoded operation row.
pub(crate) struct StoredOperation {
    pub principal: Principal,
    pub digest: OperationDigest,
    pub state: OperationState,
    pub admitted_epoch: AuthorityEpoch,
    pub admitted_sequence: EventCut,
    pub completed_sequence: EventCut,
    pub result: Option<CommandResult>,
    pub final_state: Option<FinalState>,
}

impl StoredOperation {
    /// The public answer for this row.
    pub(crate) fn into_result(self, operation_id: OperationId) -> Result<OperationResult, Error> {
        let outcome = match self.state {
            OperationState::Pending => OperationOutcome::Pending,
            OperationState::Succeeded => {
                let result = self.result.ok_or_else(|| {
                    Error::Corrupt("succeeded operation has no stored result".to_owned())
                })?;
                OperationOutcome::Succeeded { result }
            }
            OperationState::Tombstoned => {
                let final_state = self.final_state.ok_or_else(|| {
                    Error::Corrupt("tombstoned operation has no final state".to_owned())
                })?;
                OperationOutcome::Tombstoned { final_state }
            }
            other @ (OperationState::Rejected | OperationState::Indeterminate) => {
                return Err(Error::Corrupt(format!(
                    "operation state {} is not written by this slice",
                    other.as_str()
                )));
            }
        };
        Ok(OperationResult {
            operation_id,
            command_digest: self.digest,
            state: self.state,
            admitted_epoch: self.admitted_epoch,
            admitted_sequence: self.admitted_sequence,
            completed_sequence: self.completed_sequence,
            outcome,
        })
    }
}

/// Insert the `PENDING` admission row inside the command's transaction.
#[allow(clippy::too_many_arguments, reason = "one row's columns, written once")]
pub(crate) fn admit(
    tx: &Transaction<'_>,
    coordinator_id: crate::id::CoordinatorId,
    operation_id: OperationId,
    kind_code: u16,
    principal: Principal,
    digest: OperationDigest,
    admitted_epoch: AuthorityEpoch,
    created: Option<ObjectRef>,
    now: u64,
) -> Result<(), Error> {
    let (created_kind, created_id) = created.map_or((None, None), |object| {
        (
            Some(i64::from(object.kind().code())),
            Some(object.id_bytes().to_vec()),
        )
    });
    tx.execute(
        "INSERT INTO operation (
            coordinator_id, id, kind, principal, digest, state, admitted_epoch,
            admitted_sequence, completed_sequence, result_json, created_object_kind,
            created_object_id, final_state, created_at, completed_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, 0, NULL, ?8, ?9, NULL, ?10, NULL)",
        params![
            coordinator_id.as_bytes().as_slice(),
            operation_id.as_bytes().as_slice(),
            i64::from(kind_code),
            principal.as_bytes().as_slice(),
            digest.as_bytes().as_slice(),
            STATE_PENDING,
            sql_int(admitted_epoch.get())?,
            created_kind,
            created_id,
            sql_int(now)?,
        ],
    )?;
    Ok(())
}

/// Move the admitted row to `SUCCEEDED` with its result and event span.
pub(crate) fn finalize(
    tx: &Transaction<'_>,
    coordinator_id: crate::id::CoordinatorId,
    operation_id: OperationId,
    result: &CommandResult,
    admitted_sequence: EventCut,
    completed_sequence: EventCut,
    now: u64,
) -> Result<(), Error> {
    let result_json = serde_json::to_string(result)?;
    let changed = tx.execute(
        "UPDATE operation
         SET state = ?1, admitted_sequence = ?2, completed_sequence = ?3,
             result_json = ?4, completed_at = ?5
         WHERE coordinator_id = ?6 AND id = ?7 AND state = ?8",
        params![
            STATE_SUCCEEDED,
            sql_int(admitted_sequence.get())?,
            sql_int(completed_sequence.get())?,
            result_json,
            sql_int(now)?,
            coordinator_id.as_bytes().as_slice(),
            operation_id.as_bytes().as_slice(),
            STATE_PENDING,
        ],
    )?;
    if changed != 1 {
        return Err(Error::Corrupt(
            "admitted operation row disappeared before finalization".to_owned(),
        ));
    }
    Ok(())
}

/// Load one operation row, if it exists.
pub(crate) fn load(
    conn: &Connection,
    coordinator_id: crate::id::CoordinatorId,
    operation_id: OperationId,
) -> Result<Option<StoredOperation>, Error> {
    let raw = conn
        .query_row(
            "SELECT principal, digest, state, admitted_epoch, admitted_sequence,
                    completed_sequence, result_json, final_state,
                    created_object_kind, created_object_id
             FROM operation WHERE coordinator_id = ?1 AND id = ?2",
            params![
                coordinator_id.as_bytes().as_slice(),
                operation_id.as_bytes().as_slice()
            ],
            |row| {
                Ok(RawOperation {
                    principal: row.get(0)?,
                    digest: row.get(1)?,
                    state: row.get(2)?,
                    admitted_epoch: row.get(3)?,
                    admitted_sequence: row.get(4)?,
                    completed_sequence: row.get(5)?,
                    result_json: row.get(6)?,
                    final_state: row.get(7)?,
                    created_object_kind: row.get(8)?,
                    created_object_id: row.get(9)?,
                })
            },
        )
        .optional()?;
    raw.map(decode).transpose()
}

struct RawOperation {
    principal: Vec<u8>,
    digest: Vec<u8>,
    state: i64,
    admitted_epoch: i64,
    admitted_sequence: i64,
    completed_sequence: i64,
    result_json: Option<String>,
    final_state: Option<i64>,
    created_object_kind: Option<i64>,
    created_object_id: Option<Vec<u8>>,
}

fn decode(raw: RawOperation) -> Result<StoredOperation, Error> {
    let principal = Principal::from_slice(&raw.principal)?;
    let digest = OperationDigest::from_slice(&raw.digest)?;
    let state = OperationState::from_code(raw.state)?;
    let admitted_epoch = AuthorityEpoch::new(sql_u64(raw.admitted_epoch)?)?;
    let admitted_sequence = EventCut::from_raw(sql_u64(raw.admitted_sequence)?);
    let completed_sequence = EventCut::from_raw(sql_u64(raw.completed_sequence)?);
    if completed_sequence < admitted_sequence {
        return Err(Error::Corrupt(
            "operation completed before it was admitted".to_owned(),
        ));
    }
    let result = match raw.result_json {
        Some(json) => Some(serde_json::from_str(&json)?),
        None => None,
    };
    let final_state = match raw.final_state {
        Some(code) => Some(FinalState::from_code(code)?),
        None => None,
    };
    check_created(raw.created_object_kind, raw.created_object_id.as_deref())?;
    Ok(StoredOperation {
        principal,
        digest,
        state,
        admitted_epoch,
        admitted_sequence,
        completed_sequence,
        result,
        final_state,
    })
}

fn check_created(kind: Option<i64>, id: Option<&[u8]>) -> Result<(), Error> {
    match (kind, id) {
        (None, None) => Ok(()),
        (Some(code), Some(bytes)) => {
            let code = u16::try_from(sql_u64(code)?)
                .map_err(|_| Error::Corrupt("created object kind exceeds u16".to_owned()))?;
            ObjectKind::from_code(code)?;
            let Ok(raw) = <[u8; 16]>::try_from(bytes) else {
                return Err(Error::Corrupt(
                    "created object id is not 16 bytes".to_owned(),
                ));
            };
            ObjectRef::new(ObjectKind::from_code(code)?, raw)
                .map_err(|_| Error::Corrupt("created object id is all zeros".to_owned()))?;
            Ok(())
        }
        _ => Err(Error::Corrupt(
            "operation created object columns are half set".to_owned(),
        )),
    }
}

/// Tombstone final results completed at or before `floor_secs`.
pub(crate) fn tombstone_due(tx: &Transaction<'_>, floor_secs: u64) -> Result<u64, Error> {
    let changed = tx.execute(
        "UPDATE operation
         SET state = 4,
             final_state = CASE state WHEN 1 THEN 1 WHEN 2 THEN 2 WHEN 3 THEN 3 ELSE final_state END,
             result_json = NULL
         WHERE state IN (1, 2, 3) AND completed_at IS NOT NULL AND completed_at <= ?1",
        params![sql_int(floor_secs)?],
    )?;
    u64::try_from(changed).map_err(|_| Error::Corrupt("negative row count".to_owned()))
}

/// One tombstone candidate: its key and the object it created, if any.
pub(crate) struct Tombstone {
    pub coordinator_id: [u8; 16],
    pub operation_id: [u8; 16],
    pub created: Option<(ObjectKind, [u8; 16])>,
}

/// Load every current tombstone.
pub(crate) fn tombstones(tx: &Transaction<'_>) -> Result<Vec<Tombstone>, Error> {
    let mut statement = tx.prepare(
        "SELECT coordinator_id, id, created_object_kind, created_object_id
         FROM operation WHERE state = 4",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, Vec<u8>>(0)?,
            row.get::<_, Vec<u8>>(1)?,
            row.get::<_, Option<i64>>(2)?,
            row.get::<_, Option<Vec<u8>>>(3)?,
        ))
    })?;
    let mut tombstones = Vec::new();
    for row in rows {
        let (coordinator, operation, kind, id) = row?;
        tombstones.push(Tombstone {
            coordinator_id: fixed_16(&coordinator, "coordinator id")?,
            operation_id: fixed_16(&operation, "operation id")?,
            created: decode_created(kind, id.as_deref())?,
        });
    }
    Ok(tombstones)
}

/// Delete one tombstone row.
pub(crate) fn delete(tx: &Transaction<'_>, tombstone: &Tombstone) -> Result<(), Error> {
    tx.execute(
        "DELETE FROM operation WHERE coordinator_id = ?1 AND id = ?2 AND state = 4",
        params![
            tombstone.coordinator_id.as_slice(),
            tombstone.operation_id.as_slice()
        ],
    )?;
    Ok(())
}

fn decode_created(
    kind: Option<i64>,
    id: Option<&[u8]>,
) -> Result<Option<(ObjectKind, [u8; 16])>, Error> {
    match (kind, id) {
        (None, None) => Ok(None),
        (Some(code), Some(bytes)) => {
            let code = u16::try_from(sql_u64(code)?)
                .map_err(|_| Error::Corrupt("created object kind exceeds u16".to_owned()))?;
            Ok(Some((
                ObjectKind::from_code(code)?,
                fixed_16(bytes, "created object id")?,
            )))
        }
        _ => Err(Error::Corrupt(
            "operation created object columns are half set".to_owned(),
        )),
    }
}

fn fixed_16(bytes: &[u8], field: &'static str) -> Result<[u8; 16], Error> {
    <[u8; 16]>::try_from(bytes).map_err(|_| Error::Corrupt(format!("{field} is not 16 bytes")))
}
