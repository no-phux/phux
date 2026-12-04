//! The [`Command`] variants that reach the serving host itself: file
//! transfer, and checkout methods.

use super::Command;
use crate::checkout::{CHECKOUT_CONTRACT, CheckoutRequest};
use crate::ids::ResourceId;

/// Appends the host-operation [`Command`] variants to the list being built
/// and hands it to `$next`; see `command_enum!` in `command.rs`.
macro_rules! host_commands {
    ($next:ident!($($rest:tt)*) $($done:tt)*) => {
        $next!($($rest)* $($done)*
    /// Write one acknowledged chunk into the host's server-owned upload
    /// sandbox; the server chooses the path. Retries are
    /// idempotent, and the final chunk carries the SHA-256 digest.
    PutFile {
        /// Non-zero client-generated identifier stable across chunk retries.
        upload_id: FileUploadId,
        /// A Terminal on the host that must be able to read the completed file.
        terminal_id: ResourceId,
        /// Filename extension without a leading dot.
        extension: String,
        /// Byte offset at which this chunk begins.
        offset: u64,
        /// Raw file bytes for this chunk. A shared buffer so a retry does
        /// not keep a second copy.
        data: bytes::Bytes,
        /// Whether this is the final chunk.
        final_chunk: bool,
        /// Expected whole-file SHA-256 digest; required on the final chunk.
        sha256: Option<[u8; 32]>,
    },
    /// Read one bounded chunk of a file the serving user can read, on this
    /// server or on the named satellite. The reply is
    /// [`CommandValue::FileChunk`]; the chunk that reaches the end carries
    /// the whole-file SHA-256.
    GetFile {
        /// A satellite of the serving hub whose filesystem is read; `None`
        /// reads the serving server's own.
        host: Option<String>,
        /// Absolute UTF-8 path on that host.
        path: String,
        /// Byte offset at which this chunk begins.
        offset: u64,
        /// Most bytes to return, at most
        /// [`MAX_FILE_UPLOAD_CHUNK`](super::MAX_FILE_UPLOAD_CHUNK).
        max_bytes: u32,
    },
    /// One operation on a named share. The reply is
    /// [`CommandValue::Json`](super::CommandValue::Json) carrying a
    /// [`ShareAnswer`](crate::share::ShareAnswer). Advertised only while
    /// `[share] enabled` is true (`features_ext2.SHARE`).
    Share {
        /// The share's name, from `[[share.entries]]`.
        name: String,
        /// The operation.
        request: crate::share::ShareRequest,
    },
    /// The provider endpoint of the `AgentSession` `agent_session_id`: where
    /// its program's own server listens and the credential it takes
    /// ([`crate::agent_endpoint`]). `INPUT` on the session's parent Terminal
    /// and on the server (`docs/security.md#agent-provider-endpoints`). The
    /// reply is [`CommandValue::AgentEndpoint`](super::CommandValue::AgentEndpoint);
    /// gated on `features_ext2.AGENT_SESSION_ENDPOINT`.
    AgentSessionEndpoint {
        /// The `AgentSession` resource.
        agent_session_id: ResourceId,
    },
    /// One typed Git operation on the checkout `terminal_id` is in, resolved
    /// from the Terminal's live working directory by the server that owns
    /// it. The reply is [`CommandValue::Checkout`].
    Checkout {
        /// The Terminal whose working directory selects the checkout.
        terminal_id: ResourceId,
        /// The operation.
        request: crate::checkout::CheckoutRequest,
        /// The answer contract the client reads
        /// ([`CHECKOUT_CONTRACT`](crate::checkout::CHECKOUT_CONTRACT)): a
        /// trailing byte, absent (1) from an older client and skipped by an
        /// older server.
        contract: u8,
    },
        );
    };
}

impl Command {
    /// `CHECKOUT` of `request` on `terminal_id`'s checkout, at this build's
    /// answer contract.
    #[must_use]
    pub const fn checkout(terminal_id: ResourceId, request: CheckoutRequest) -> Self {
        Self::Checkout {
            terminal_id,
            request,
            contract: CHECKOUT_CONTRACT,
        }
    }
}
