//! Mail between agents and claims on paths, and the keeper that writes them.
//!
//! One SQLite file per phux state directory, `work/work-v1.sqlite`, mode
//! `0600`, `PRAGMA user_version = 3`. A newer `user_version` is refused.
//!
//! One keeper process per store holds the store lock and is its only
//! writer ([`run_keeper`]). Every surface calls it through [`Client`], which
//! starts a keeper when none answers. Nothing outside the keeper opens a
//! [`Store`].
//!
//! A message carries an [`OperationId`]. Replaying the same id with the same
//! contents is a no-op; a different body is a conflict. A harness waits for its
//! agent's mail with [`Client::wait_mail`]: the keeper parks the request until
//! a message arrives or the deadline passes, then hands each message over once.
//! A hub's store also carries its satellites' mail and claims ([`federation`]).
//!
//! Who only asks the keeper builds this without its `store`, and so without
//! SQLite. The edge does.
//!
//! phux 1.x kept its tasks in the same file. Their tables stay as they are, so
//! that phux still opens the file; here they are only read ([`old_tasks`]).

#![forbid(unsafe_code)]
#![deny(missing_docs)]
// Private modules share helpers. `pub` would trip `unreachable_pub`;
// `pub(crate)` is the visibility those helpers actually have.

mod client;
mod coord;
mod endpoint;
mod error;
mod id;
#[cfg(feature = "store")]
mod lock;
#[cfg(feature = "store")]
mod old;
#[cfg(feature = "store")]
mod operation;
#[cfg(feature = "store")]
mod schema;
#[cfg(feature = "store")]
mod service;
#[cfg(feature = "store")]
pub mod snapshot;
#[cfg(feature = "store")]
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
pub use endpoint::{DB_FILE, Endpoint, Joined, store_path};
pub use error::Error;
pub use id::{OpaqueId, OperationId};
#[cfg(feature = "store")]
pub use old::{OldTask, old_tasks};
#[cfg(feature = "store")]
pub use service::{KeeperExit, run_keeper};
#[cfg(feature = "store")]
pub use store::Store;

#[cfg(test)]
mod frozen_store_tests;
