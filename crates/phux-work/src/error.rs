//! Work store failures. Store refusals leave the file as it was.
//!
//! A keeper exchange can fail after commit. Keep the original operation identity
//! and reconcile rather than blindly submitting an uncertain write under a new id.

/// Why a work store operation failed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The filesystem refused a create, lock, or permission change.
    #[error("work store io: {0}")]
    Io(#[from] std::io::Error),
    /// SQLite refused a statement.
    #[cfg(feature = "store")]
    #[error("work store: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// A stored JSON snapshot did not encode or decode.
    #[error("work store json: {0}")]
    Json(#[from] serde_json::Error),
    /// `PRAGMA user_version` is not the version this binary reads.
    #[error("work store schema version {found} is newer than this binary reads ({supported})")]
    UnsupportedSchema {
        /// The version stored in the file.
        found: i64,
        /// The newest version this binary reads.
        supported: i64,
    },
    /// Another process holds the store lock and no keeper answered.
    #[error("another process holds the work store; try again")]
    Busy,
    /// Keepers of another phux version answered every try. Each of them turned
    /// the request away unread by the store.
    #[error(
        "another phux version keeps answering for the work store (build {keeper}); nothing was \
         written"
    )]
    OtherBuild {
        /// The other version's build.
        keeper: String,
    },
    /// The keeper could not be started or broke the request exchange.
    #[error("work keeper: {0}")]
    Keeper(String),
    /// The hub was not reached or turned this computer away, before it was asked
    /// for anything.
    #[error("{0}; nothing was sent")]
    NotAsked(String),
    /// The hub was asked, and gone before it answered. Only a wait ends with
    /// this, which writes nothing: any other call ends with [`Self::Keeper`].
    #[error("{0}")]
    HubLost(String),
    /// The keeper's store failed; the text is the keeper's own error.
    #[error("{0}")]
    Store(String),
    /// This operation id was already admitted for a different body.
    #[error("operation {operation_id} was already used for a different write")]
    OperationConflict {
        /// Hex operation id.
        operation_id: String,
    },
    /// The operation id is not 32 hex digits, or it is all zeros.
    #[error("operation id must be 32 hex digits and not all zeros: {0}")]
    InvalidOperationId(String),
    /// A text field is empty, too long, or contains a NUL.
    #[error("{field} {reason}")]
    InvalidText {
        /// Field name.
        field: String,
        /// What is wrong with the value.
        reason: String,
    },
    /// No message with this id was sent to this reader.
    #[error("no message {id} for {reader}")]
    NoMail {
        /// Hex message id.
        id: String,
        /// The reader that asked.
        reader: String,
    },
    /// The recipient is on a machine that does not read its mail here.
    #[error(
        "mail to {address} reaches nobody: {}; nothing was sent",
        if address.starts_with("hub/") {
            "no machine has joined this one as its hub"
        } else {
            "that machine has not joined this hub"
        }
    )]
    NotJoined {
        /// The recipient, as written.
        address: String,
    },
    /// This holder has no live lease at the supplied fence.
    #[error("no live claim at fence {fence} for this holder")]
    NoClaim {
        /// The requested lease incarnation.
        fence: u64,
    },
    /// The operating system could not mint an id.
    #[error("could not mint an id: {0}")]
    Random(String),
    /// A row on disk breaks a store invariant.
    #[error("work store corrupt: {0}")]
    Corrupt(String),
}

impl Error {
    /// Whether a failed write lacks proof that it was not committed.
    ///
    /// Transport and storage errors are conservative, as is a conflict with an
    /// already-admitted identity. New error variants default to uncertainty.
    #[must_use]
    pub const fn write_outcome_unknown(&self) -> bool {
        !matches!(
            self,
            Self::UnsupportedSchema { .. }
                | Self::Busy
                | Self::OtherBuild { .. }
                | Self::InvalidOperationId(_)
                | Self::InvalidText { .. }
                | Self::NoMail { .. }
                | Self::NoClaim { .. }
                | Self::NotJoined { .. }
                | Self::NotAsked(_)
                | Self::HubLost(_)
        )
    }

    pub(crate) fn invalid_text(field: &str, reason: &str) -> Self {
        Self::InvalidText {
            field: field.to_owned(),
            reason: reason.to_owned(),
        }
    }
}
