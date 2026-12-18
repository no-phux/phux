//! Durable work coordinator event authority: the storage and activation core.
//!
//! This crate is the internal core of the coordinator spec archived at
//! commit `d21db2e3` and ADR-0097. It is a library only: no wire frame,
//! socket, codec, or capability is advertised here. A later slice puts the
//! paired-only endpoint in front of it.
//!
//! The store is one SQLite file, `coordinator-v1.sqlite`, mode `0600`, under a
//! `0700` directory, with a `0600` lock file beside it. `PRAGMA user_version`
//! is `1`; a newer file is refused at open with [`Error::UnsupportedSchema`],
//! and corruption is reported as [`Error::Corrupt`] instead of being rebuilt.
//! One process holds the exclusive lock and is the only writer.
//!
//! Activation ([`Coordinator::activate`]) mints a fresh [`IncarnationId`] and
//! asks an [`AuthorityWitness`] for a short-lived [`ActivationCertificate`]
//! over an epoch strictly greater than both the store's and the witness's.
//! The certificate's epoch, activation sequence, and fencing token hash are
//! installed durably before the returned [`AuthorityGuard`] is usable.
//! Every mutation and lookup checks the guard against the in-memory lease and
//! every mutation rechecks the durable authority row inside its transaction.
//! A copied store cannot activate while the witness lease is live.
//!
//! Every command is a closed typed [`Command`]. Admitted operations are keyed
//! by `(CoordinatorId, OperationId)`; the same principal and command digest
//! replays the stored result with zero new events, while a changed digest or
//! principal is [`Error::OperationConflict`]. Admission, events, and the
//! final result share one immediate transaction. Object state lives only in
//! the ordered event log: [`Projection`] is a pure reducer over events, and
//! the live projection is maintained from the same reducer.
//!
//! Bindings are created only by [`Command::OpenBinding`] with an exact typed
//! [`BindingRef`]. Nothing consults a PID, title, cwd, ordinal, or host
//! metadata string to adopt a terminal.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod command;
mod error;
mod event;
mod id;
mod lock;
mod operation;
mod projection;
mod schema;
mod store;
mod witness;

pub use command::{
    BindingEndReason, BindingRef, Command, CommandEnvelope, CommandKind, MAX_DOCUMENT_BYTES,
    MAX_MESSAGE_BYTES, MAX_PRECONDITIONS, MAX_RESOURCE_ID_BYTES, ObjectKind, ObjectRef,
    OperationDigest, Precondition, RetentionPolicy, SignalKind, operation_digest,
};
pub use error::{ActivationRefusal, Error, StaleReason};
pub use event::{Event, EventKind, MAX_EVENT_PAGE};
pub use id::{
    ActivationSequence, ArtifactId, AuthorityEpoch, AuthorityGuard, BindingId, CoordinatorId,
    DeliverySequence, EffectAttemptId, EventCut, EventId, EventSequence, IncarnationId,
    ObjectRevision, ObjectiveId, OperationId, Principal, RunId, SignalId, WorkSessionId,
};
pub use operation::{CommandResult, FinalState, OperationOutcome, OperationResult, OperationState};
pub use projection::{
    BindingRecord, BindingState, EventPayload, ObjectiveRecord, ObjectiveState, Projection,
    RetentionRecord, RunRecord, RunState, SignalRecord, SignalState, WorkSessionRecord,
    WorkSessionState,
};
pub use store::{Coordinator, PruneReport};
pub use witness::{
    ActivationCertificate, ActivationRequest, AuthorityWitness, Clock, LocalWitness,
    MAX_CERTIFICATE_SECS, ManualClock, SystemClock,
};
