//! Mail between agents: send, read, acknowledge, and take for delivery.
//!
//! Reading and acknowledging are the recipient's own bookkeeping. Taking
//! is the harness's: it is handed each unread message once, which marks it
//! injected so it reaches an agent's conversation at most once. A message
//! injected but never read stays unread in the inbox.

use serde::{Deserialize, Serialize};

use crate::id::{OpaqueId, OperationId};

/// Longest a wait may hold the keeper connection, in milliseconds.
pub const MAX_WAIT_MS: u64 = 60 * 60 * 1000;

/// `send` arguments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendMail {
    /// Thread slug.
    pub thread: String,
    /// Sender address.
    pub from: String,
    /// Recipient addresses.
    pub to: Vec<String>,
    /// Message text.
    pub body: String,
    /// Repeating this id with the same body returns the first result.
    pub operation_id: OperationId,
}

/// One message as one recipient sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Mail {
    /// Opaque id.
    #[schemars(with = "String")]
    pub id: OpaqueId,
    /// Thread slug.
    pub thread: String,
    /// Sender, as written.
    pub from: String,
    /// Every recipient, as written.
    pub to: Vec<String>,
    /// Message text.
    pub body: String,
    /// RFC 3339 send time.
    pub created_at: String,
    /// When this reader first read it; null while unread. Always null on a
    /// message the reader sent.
    pub read_at: Option<String>,
    /// When this reader acknowledged it.
    pub acked_at: Option<String>,
}

/// The result of a send.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sent {
    /// The stored message.
    pub mail: Mail,
    /// True when the operation id was already on disk and nothing changed.
    pub idempotent_replay: bool,
}

/// What a read returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadMail {
    /// Whose mail.
    pub reader: String,
    /// Only this thread, including what the reader sent in it.
    pub thread: Option<String>,
    /// Include messages already read.
    pub all: bool,
    /// Mark what is returned as read.
    pub mark_read: bool,
    /// At most this many, newest kept. Zero means the maximum.
    pub limit: u32,
}

/// Acknowledge one message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AckMail {
    /// Whose acknowledgement.
    pub reader: String,
    /// Which message.
    pub id: OpaqueId,
}

/// Take a reader's undelivered mail, waiting up to `timeout_ms` for some.
///
/// Undelivered means neither read nor taken before. What is returned is
/// marked taken in the same transaction, so concurrent takers for one
/// reader never receive the same message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitMail {
    /// Whose mail.
    pub reader: String,
    /// How long the keeper holds the request open when nothing is waiting.
    /// Zero answers at once. At most [`MAX_WAIT_MS`].
    pub timeout_ms: u64,
    /// At most this many, oldest first. Zero means the maximum, 16.
    pub limit: u32,
}

/// Return taken messages to the reader's undelivered mail, because they
/// never reached the agent's conversation: the reply to the taker was lost,
/// or the harness could not inject them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseMail {
    /// Whose mail.
    pub reader: String,
    /// The taken messages. Ids not taken by this reader are ignored.
    pub ids: Vec<OpaqueId>,
}

/// Commit an admitted batch or return a refused batch to the inbox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettleMail {
    /// Whose mail.
    pub reader: String,
    /// The particular take this settlement applies to.
    pub receipt: OperationId,
    /// True after the harness admitted the batch.
    pub delivered: bool,
}
