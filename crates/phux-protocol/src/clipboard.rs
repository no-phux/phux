//! The clipboard of the person typing into a pane, from a process in it
//! (`features_ext2.CLIPBOARD`, `docs/scripting.md#the-clipboard`).
//!
//! `CLIPBOARD_COPY` and `CLIPBOARD_PASTE` name the Terminal they come from.
//! The server forwards each as a `clipboard` event to one client only: the
//! attached one that last typed into the pane, if it offered `CLIPBOARD` at
//! `HELLO`. That client treats a copy as the pane's own OSC 52 write and a
//! paste as its OSC 52 read, under the same `defaults.clipboard-write` and
//! `defaults.clipboard-read` policies, prompts and audit. It answers a
//! paste with `CLIPBOARD_REPLY`, which the server hands to the waiting
//! request instead of the pane, or with `CLIPBOARD_REFUSE`.
//!
//! A copy is answered `OK` once forwarded. A paste is answered with the text
//! (`BYTES`), `PERMISSION_DENIED` when refused as [`ClipboardRefusal::Disabled`]
//! or [`ClipboardRefusal::Declined`], or `UNAVAILABLE` otherwise and when
//! unanswered for [`CLIPBOARD_SECS`]. Both are `CLIENT_NOT_FOUND` with no
//! such client, a paste is `RESOURCE_EXHAUSTED` while the pane has one
//! waiting, and a copy over `MAX_CLIPBOARD_TEXT` is `INVALID_COMMAND`.

/// How long the server holds a paste for the client's answer.
pub const CLIPBOARD_SECS: u64 = 60;

/// One clipboard step ([`Command::Clipboard`](crate::wire::frame::Command::Clipboard));
/// each has its own command tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipboardOp {
    /// `CLIPBOARD_COPY`: put `text` on the clipboard.
    Copy {
        /// UTF-8, at most `MAX_CLIPBOARD_TEXT` bytes.
        text: String,
    },
    /// `CLIPBOARD_PASTE`: read the clipboard.
    Paste,
    /// `CLIPBOARD_REFUSE`: the client asked will not answer the Terminal's
    /// paste.
    Refuse {
        /// Why.
        reason: ClipboardRefusal,
    },
}

wire_enum! { to_u8 / from_u8 else Unavailable;
/// Why a client refused a paste.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClipboardRefusal {
    /// The pane is not the client's focused one, another question is up, or
    /// the client's terminal did not answer.
    Unavailable = 0,
    /// The client's `defaults.clipboard-read` is `deny`.
    Disabled = 1,
    /// The person declined.
    Declined = 2,
}
}
