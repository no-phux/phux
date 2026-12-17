//! The single-writer coordinator store: activation, admission, lookup,
//! bounded event reads, and retention.
//!
//! Object state lives only in the ordered event log; the in-memory
//! [`Projection`] is the reducer's result and is rebuilt from the log at open.
//! A command is planned against the current projection, admitted as
//! `PENDING`, appended as one or more events, and finalized to `SUCCEEDED` in
//! one immediate transaction. The live projection changes only after commit.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rusqlite::{Connection, OptionalExtension as _, Transaction, TransactionBehavior, params};

use crate::command::{
    BindingEndReason, BindingRef, Command, CommandEnvelope, ObjectKind, OperationDigest,
    Precondition, RetentionPolicy, canonical_preconditions, operation_digest,
};
use crate::error::{ActivationRefusal, Error, StaleReason};
use crate::event::{self, Event, EventKind};
use crate::id::{
    AuthorityEpoch, AuthorityGuard, BindingId, CoordinatorId, EventCut, IncarnationId,
    ObjectRevision, ObjectiveId, OperationId, Principal, RunId, SignalId, WorkSessionId,
};
use crate::lock::{self, FileLock};
use crate::operation::{self, CommandResult, OperationOutcome, OperationResult, OperationState};
use crate::projection::{
    BindingRecord, BindingState, EventPayload, ObjectiveRecord, ObjectiveState, Projection,
    RetentionRecord, RunRecord, RunState, SignalRecord, SignalState, WorkSessionRecord,
    WorkSessionState,
};
use crate::schema::{self, sql_u64};
use crate::witness::{
    ActivationCertificate, ActivationRequest, AuthorityWitness, Clock, MAX_CERTIFICATE_SECS,
    SystemClock,
};

/// What one retention pass did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PruneReport {
    /// Final results moved to `TOMBSTONED` by this pass.
    pub tombstoned: u64,
    /// Tombstones deleted by this pass because no created state remains.
    pub deleted: u64,
}

/// The activated authority held in memory for the life of this open store.
#[derive(Debug, Clone, Copy)]
struct ActiveAuthority {
    guard: AuthorityGuard,
    incarnation_id: IncarnationId,
    expires_at: u64,
}

/// The durable activation fence read from the `authority` row.
#[derive(Debug, Clone, Copy)]
struct Activation {
    epoch: AuthorityEpoch,
    sequence: u64,
    fencing_token_sha256: [u8; 32],
    expires_at: u64,
}

/// The single `authority` row: lineage plus the latest installed activation.
#[derive(Debug, Clone)]
struct AuthorityRow {
    coordinator_id: CoordinatorId,
    activation: Option<Activation>,
}

/// One writer for one coordinator store.
///
/// Holds the exclusive `flock` for its lifetime. Dropping it releases the
/// lock and leaves the durable store untouched.
#[allow(
    clippy::struct_field_names,
    reason = "coordinator_id names the durable lineage id"
)]
#[derive(Debug)]
pub struct Coordinator {
    conn: Connection,
    _lock: FileLock,
    clock: Arc<dyn Clock>,
    coordinator_id: CoordinatorId,
    active: Option<ActiveAuthority>,
    projection: Projection,
}

impl Coordinator {
    /// Open `path`, creating schema version 1 when the file is new.
    ///
    /// Blocks while another process holds the store lock. Uses the system
    /// wall clock.
    ///
    /// # Errors
    ///
    /// [`Error::UnsupportedSchema`] when `user_version` is newer,
    /// [`Error::Corrupt`] for a damaged file, and [`Error::Io`] or
    /// [`Error::Sqlite`] when the file cannot be opened.
    pub fn open(path: &Path) -> Result<Self, Error> {
        Self::open_locking(path, true, Arc::new(SystemClock))
    }

    /// Like [`Coordinator::open`], but returns [`Error::Busy`] immediately
    /// when another writer holds the lock.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when the lock is held, plus the errors of
    /// [`Coordinator::open`].
    pub fn try_open(path: &Path) -> Result<Self, Error> {
        Self::open_locking(path, false, Arc::new(SystemClock))
    }

    /// Open with an explicit clock, for expiry tests.
    ///
    /// # Errors
    ///
    /// The errors of [`Coordinator::open`].
    pub fn open_with_clock(path: &Path, clock: Arc<dyn Clock>) -> Result<Self, Error> {
        Self::open_locking(path, true, clock)
    }

    /// Try to open with an explicit clock without blocking.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when the lock is held, plus the errors of
    /// [`Coordinator::open_with_clock`].
    pub fn try_open_with_clock(path: &Path, clock: Arc<dyn Clock>) -> Result<Self, Error> {
        Self::open_locking(path, false, clock)
    }

    /// The coordinator lineage id, stable across restart.
    #[must_use]
    pub const fn coordinator_id(&self) -> CoordinatorId {
        self.coordinator_id
    }

    /// The guard of the current activation, if activated.
    #[must_use]
    pub const fn active_guard(&self) -> Option<AuthorityGuard> {
        match &self.active {
            Some(active) => Some(active.guard),
            None => None,
        }
    }

    /// The fresh incarnation id minted by the current activation, if any.
    ///
    /// Changes on every activation; the durable store keeps the latest one.
    #[must_use]
    pub const fn incarnation_id(&self) -> Option<IncarnationId> {
        match &self.active {
            Some(active) => Some(active.incarnation_id),
            None => None,
        }
    }

    /// Activate the store against `witness`.
    ///
    /// Acquire the store lock (already held), validate integrity and schema
    /// (done at open), mint a fresh [`IncarnationId`], choose an epoch
    /// strictly greater than both the stored and the witness's epoch, request
    /// a certificate over that exact coordinator, epoch, and incarnation,
    /// durably install its epoch, activation sequence, and fencing token
    /// hash, and only then return the guard that binds this activation.
    ///
    /// # Errors
    ///
    /// [`Error::ActivationRefused`] when the witness refuses (for example a
    /// prior lease is active or the epoch does not advance),
    /// [`Error::Conflict`] when this handle is already active, and storage
    /// errors. Nothing is installed on failure.
    pub fn activate(&mut self, witness: &dyn AuthorityWitness) -> Result<AuthorityGuard, Error> {
        let now = self.clock.now_secs();
        if let Some(active) = &self.active
            && now < active.expires_at
        {
            return Err(Error::Conflict {
                object: "authority",
                reason: "this handle is already activated".to_owned(),
            });
        }
        let row = load_authority_row(&self.conn)?
            .ok_or_else(|| Error::Corrupt("authority row is missing".to_owned()))?;
        if row.coordinator_id != self.coordinator_id {
            return Err(Error::Corrupt(
                "authority coordinator id changed under the lock".to_owned(),
            ));
        }
        let proposed = proposed_epoch(&row, witness, self.coordinator_id)?;
        let incarnation_id = IncarnationId::generate()?;
        let request = ActivationRequest {
            coordinator_id: self.coordinator_id,
            authority_epoch: proposed,
            incarnation_id,
        };
        let certificate = witness.activate(&request, now)?;
        let stored_sequence = row
            .activation
            .as_ref()
            .map(|activation| activation.sequence);
        if let Err(refusal) = check_certificate(&certificate, &request, now, stored_sequence) {
            let _ = witness.relinquish(&certificate);
            return Err(refusal);
        }
        let token_sha256 = certificate.fencing_token_sha256();
        if let Err(err) = self.install_activation(&request, &certificate, &token_sha256, now) {
            let _ = witness.relinquish(&certificate);
            return Err(err);
        }
        let guard = AuthorityGuard {
            coordinator_id: self.coordinator_id,
            authority_epoch: proposed,
            activation_sequence: certificate.activation_sequence,
            fencing_token_sha256: token_sha256,
        };
        self.active = Some(ActiveAuthority {
            guard,
            incarnation_id,
            expires_at: certificate.expires_at,
        });
        Ok(guard)
    }

    /// Admit and apply one typed command under `guard`.
    ///
    /// Checks the guard, validates the command and its preconditions, and
    /// opens one immediate transaction. Inside it the durable authority row
    /// is rechecked against `guard`; an operation already admitted under the
    /// same `(CoordinatorId, OperationId)` with the same principal and digest
    /// returns its stored result with no new events, while a changed digest
    /// or principal is [`Error::OperationConflict`]. Admission, the appended
    /// events, and the final result commit atomically.
    ///
    /// # Errors
    ///
    /// [`Error::StaleAuthority`], [`Error::OperationConflict`],
    /// [`Error::RevisionConflict`], [`Error::NotFound`],
    /// [`Error::ObjectExists`], [`Error::Conflict`], [`Error::Malformed`],
    /// and storage errors. A refused command writes nothing.
    pub fn submit(
        &mut self,
        guard: &AuthorityGuard,
        envelope: CommandEnvelope,
    ) -> Result<OperationResult, Error> {
        self.check_guard(guard)?;
        let CommandEnvelope {
            operation_id,
            principal,
            command,
            preconditions,
        } = envelope;
        command.validate()?;
        let preconditions = canonical_preconditions(&preconditions)?;
        let digest = operation_digest(&command, &preconditions)?;
        let now = self.clock.now_secs();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        verify_authority_row(&tx, guard, now)?;
        if let Some(stored) = operation::load(&tx, guard.coordinator_id, operation_id)? {
            return replay(stored, &principal, &digest, operation_id);
        }
        check_preconditions(&self.projection, &preconditions)?;
        let plan = plan_command(&self.projection, &command, now)?;
        let result = command_result(&command);
        operation::admit(
            &tx,
            guard.coordinator_id,
            operation_id,
            command.kind().code(),
            principal,
            digest,
            guard.authority_epoch,
            command.created_object(),
            now,
        )?;
        let events = append_plan(&tx, now, principal, operation_id, &plan)?;
        let first = events.first().map(|event| EventCut::after(event.sequence));
        let last = events.last().map(|event| EventCut::after(event.sequence));
        let (Some(first), Some(last)) = (first, last) else {
            return Err(Error::Corrupt("command planned no events".to_owned()));
        };
        operation::finalize(
            &tx,
            guard.coordinator_id,
            operation_id,
            &result,
            first,
            last,
            now,
        )?;
        let mut next = self.projection.clone();
        for event in &events {
            next.apply(event)?;
        }
        tx.commit()?;
        self.projection = next;
        Ok(OperationResult {
            operation_id,
            command_digest: digest,
            state: OperationState::Succeeded,
            admitted_epoch: guard.authority_epoch,
            admitted_sequence: first,
            completed_sequence: last,
            outcome: OperationOutcome::Succeeded { result },
        })
    }

    /// Look one operation up under `guard` without mutating anything.
    ///
    /// # Errors
    ///
    /// [`Error::StaleAuthority`] before any read, plus storage errors.
    pub fn lookup_operation(
        &self,
        guard: &AuthorityGuard,
        operation_id: OperationId,
    ) -> Result<Option<OperationResult>, Error> {
        self.check_guard(guard)?;
        let stored = operation::load(&self.conn, guard.coordinator_id, operation_id)?;
        stored
            .map(|stored| stored.into_result(operation_id))
            .transpose()
    }

    /// Read up to `limit` events strictly after `cut`, oldest first.
    ///
    /// `limit` must be in `1..=1_024`; `cut` may be zero or a sequence that
    /// the log has reached. The guard is checked before any read.
    ///
    /// # Errors
    ///
    /// [`Error::StaleAuthority`], [`Error::LimitExceeded`],
    /// [`Error::InvalidCut`], and storage errors.
    pub fn events_after(
        &self,
        guard: &AuthorityGuard,
        cut: EventCut,
        limit: usize,
    ) -> Result<Vec<Event>, Error> {
        self.check_guard(guard)?;
        if limit == 0 || limit > event::MAX_EVENT_PAGE {
            return Err(Error::LimitExceeded {
                requested: u64::try_from(limit).unwrap_or(u64::MAX),
                max: u64::try_from(event::MAX_EVENT_PAGE).unwrap_or(u64::MAX),
            });
        }
        let latest = self.projection.event_cut().get();
        if cut.get() > latest {
            return Err(Error::InvalidCut {
                cut: cut.get(),
                latest,
            });
        }
        event::read_after(&self.conn, cut, limit)
    }

    /// The live projection: the reducer's state after every committed event.
    #[must_use]
    pub const fn project(&self) -> &Projection {
        &self.projection
    }

    /// Tombstone expired final results and delete tombstones whose created
    /// state is gone.
    ///
    /// A final result older than `policy.operation_result_secs` is first
    /// rewritten as a `TOMBSTONED` row keeping its command digest, final
    /// state, and created-object reference, with the result payload cleared.
    /// A tombstone is then deleted only when the operation created no object
    /// or that object is no longer in the projection. Events are not pruned
    /// by this slice even though the byte budgets are stored.
    ///
    /// # Errors
    ///
    /// [`Error::Malformed`] for a zero field in `policy`, plus storage errors.
    pub fn prune(&mut self, now_secs: u64, policy: &RetentionPolicy) -> Result<PruneReport, Error> {
        policy.validate()?;
        let floor = now_secs.saturating_sub(policy.operation_result_secs);
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let tombstoned = operation::tombstone_due(&tx, floor)?;
        let mut deleted = 0_u64;
        for tombstone in &operation::tombstones(&tx)? {
            let created_remains = match tombstone.created {
                Some((kind, id)) => self.projection.contains(kind, &id)?,
                None => false,
            };
            if !created_remains {
                operation::delete(&tx, tombstone)?;
                deleted += 1;
            }
        }
        tx.commit()?;
        Ok(PruneReport {
            tombstoned,
            deleted,
        })
    }

    fn check_guard(&self, guard: &AuthorityGuard) -> Result<(), Error> {
        let Some(active) = &self.active else {
            return Err(Error::NotActivated);
        };
        let expected = &active.guard;
        if guard.coordinator_id != expected.coordinator_id
            || guard.authority_epoch != expected.authority_epoch
            || guard.activation_sequence != expected.activation_sequence
            || guard.fencing_token_sha256 != expected.fencing_token_sha256
        {
            return Err(Error::StaleAuthority(StaleReason::Mismatched));
        }
        if self.clock.now_secs() >= active.expires_at {
            return Err(Error::StaleAuthority(StaleReason::Expired));
        }
        Ok(())
    }

    fn install_activation(
        &mut self,
        request: &ActivationRequest,
        certificate: &ActivationCertificate,
        token_sha256: &[u8; 32],
        now: u64,
    ) -> Result<(), Error> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let row = load_authority_row(&tx)?
            .ok_or_else(|| Error::Corrupt("authority row is missing".to_owned()))?;
        if row.coordinator_id != request.coordinator_id {
            return Err(Error::Corrupt(
                "authority coordinator id changed under the lock".to_owned(),
            ));
        }
        if let Some(activation) = row.activation {
            if activation.epoch.get() >= request.authority_epoch.get() {
                return Err(Error::StaleAuthority(StaleReason::Mismatched));
            }
            if activation.sequence >= certificate.activation_sequence.get() {
                return Err(Error::ActivationRefused(
                    ActivationRefusal::CertificateMismatch,
                ));
            }
        }
        tx.execute(
            "UPDATE authority
             SET authority_epoch = ?1, activation_sequence = ?2,
                 fencing_token_sha256 = ?3, incarnation_id = ?4,
                 activated_at = ?5, expires_at = ?6
             WHERE singleton = 1",
            params![
                schema::sql_int(request.authority_epoch.get())?,
                schema::sql_int(certificate.activation_sequence.get())?,
                token_sha256.as_slice(),
                certificate.incarnation_id.as_bytes().as_slice(),
                schema::sql_int(now)?,
                schema::sql_int(certificate.expires_at)?,
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    fn open_locking(path: &Path, block: bool, clock: Arc<dyn Clock>) -> Result<Self, Error> {
        lock::create_parent(path)?;
        let lock = lock::acquire(&lock_path(path), block)?;
        let _file = lock::create_private(path)?;
        let conn = Connection::open(path)?;
        schema::prepare_supported(&conn, schema::USER_VERSION)?;
        lock::set_private_file(path)?;
        let coordinator_id = ensure_coordinator_id(&conn).map_err(schema::classify_error)?;
        let projection = load_projection(&conn).map_err(schema::classify_error)?;
        Ok(Self {
            conn,
            _lock: lock,
            clock,
            coordinator_id,
            active: None,
            projection,
        })
    }
}

/// Where `Coordinator::open` keeps the lock for `db`.
pub(crate) fn lock_path(db: &Path) -> PathBuf {
    let mut name = db.as_os_str().to_os_string();
    name.push(".lock");
    db.with_file_name(name)
}

mod authority;
mod plan;
#[cfg(test)]
mod tests;

use authority::*;
use plan::*;
