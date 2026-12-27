//! Durable work store and its keeper: the interim, single-host form of the
//! coordinator.
//!
//! One SQLite file per phux state directory, `work/work-v1.sqlite`, mode
//! `0600`, `PRAGMA user_version = 3`. A newer `user_version` is refused.
//! Rows use the coordinator nouns Objective, Run, binding, Signal, and
//! event, so the coordinator can replay them. Primary keys are opaque
//! 16-byte ids. A short alias such as `phux/3` is a display name stored
//! beside the id and allocated atomically per repo.
//!
//! One keeper process per store holds the store lock and is its only
//! writer ([`run_keeper`]). Every surface calls it through [`Client`], which
//! starts a keeper when none answers. Nothing outside the keeper opens a
//! [`Store`].
//!
//! Objective and mail mutations carry an [`OperationId`]. Replaying the same id with
//! the same contents is a no-op; a different body is a conflict. Structural
//! edits bump the objective's revision, and a write that names a stale
//! revision fails.
//!
//! An unresolved `credential_lost` signal projects the objective to
//! `needs_you`. The store will not leave that objective `working`.
//! Agent projection adds `done_unchecked`, `done`, and `failed` (schema 2).
//! Schema 3 adds exact execution bindings. An older binary refuses the file
//! at open with [`Error::UnsupportedSchema`] rather than trusting legacy
//! pane hints. The keeper stays up while any objective is `working` or
//! `queued`.
//!
//! The same keeper holds agent coordination: mail between agents and claims
//! on paths. Those tables are additive and do not change
//! `user_version`. A harness waits for its agent's mail with
//! [`Client::wait_mail`]: the keeper parks the request until a message
//! arrives or the deadline passes, then hands each message over once. A
//! hub's store also carries its satellites' mail and claims ([`federation`]).

#![forbid(unsafe_code)]
#![deny(missing_docs)]
// Private modules share helpers. `pub` would trip `unreachable_pub`;
// `pub(crate)` is the visibility those helpers actually have.

mod client;
mod coord;
#[cfg(feature = "decision-inbox")]
pub mod decision;
mod error;
mod id;
mod lock;
pub mod mission;
mod old;
mod operation;
mod schema;
mod service;
pub mod snapshot;
mod start;
mod store;
mod wire;

pub use client::{Client, Exchange, Launcher};
pub use coord::{
    ADDRESS_ENV, AckMail, Address, Claim, ClaimFilter, ClaimListDocument, ClaimListRequest,
    ClaimOutcome, ClaimReleaseDocument, ClaimReleaseRequest, ClaimRenewDocument, ClaimRenewRequest,
    ClaimTakeDocument, ClaimTakeRequest, CoordSchema, DEFAULT_CLAIM_SECS, MAX_CLAIM_SECS,
    MAX_WAIT_MS, Mail, MailAckDocument, MailAckRequest, MailReadDocument, MailReadRequest,
    MailSendDocument, MailSendRequest, ReadMail, ReleaseClaim, ReleaseMail, RenewClaim, SendMail,
    Sent, SettleMail, TakeClaim, WaitMail, WorkStoreScope, caller_address, claim_path, federation,
};
pub use error::Error;
pub use id::{Alias, ObjectiveState, OpaqueId, OperationId, RunState, SignalKind};
pub use old::{OldTask, old_tasks};
pub use service::{Endpoint, KeeperExit, run_keeper, run_keeper_with};
pub use start::{LaunchQueued, OpenRun, StartApplied, StartBinding, StartPlan, StartRequest};
pub use store::{
    AddObjective, Applied, DB_FILE, EditObjective, ListFilter, Objective, RaiseSignal,
    RevisionEdit, Signal, StateEdit, Store, store_path,
};

#[cfg(test)]
mod frozen_store_tests;
