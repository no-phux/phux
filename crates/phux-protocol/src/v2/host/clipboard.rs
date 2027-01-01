//! The clipboard of the person at a client, for a program in any block:
//! `phux clipboard`.
//!
//! The program calls [`COPY`] or [`PASTE`]. One client is asked, which waits in
//! [`NEXT`], and answers with [`REPLY`]. Nobody else hears of it. A terminal's
//! own OSC 52 goes another way: see
//! [`terminal::CLIPBOARD`](crate::v2::terminal::CLIPBOARD).

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::v2::BlockKey;

/// Puts text on it. Called with a [`Copied`], it answers `null` once the client
/// has done it, within [`SECS`].
pub const COPY: &str = "host.clipboard_copy";
/// Reads it. Called with a [`Paste`], it answers the text within [`SECS`].
pub const PASTE: &str = "host.clipboard_paste";
/// What a program asks of the clipboard of the person at this client.
///
/// Whoever reads it offers that clipboard until it leaves. Asked `{}`, it answers a
/// [`Wanted`], or `null` when none came for a while, and is then asked again.
/// Only the client that has the block in front, as its `SHOWING` says, and may
/// type into it is given one.
///
/// A client that shows a tile of a linked computer sends `SHOWING` there too,
/// without a session. That says what is in front, and attaches nobody.
pub const NEXT: &str = "host.clipboard_next";
/// What became of it. Called with a [`Reply`], it answers `null`.
pub const REPLY: &str = "host.clipboard_reply";

/// How long a client has to answer, in seconds.
pub const SECS: u64 = 60;
/// Most bytes of text either way.
pub const MOST_TEXT: usize = 1024 * 1024;

/// What [`COPY`] is asked.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Copied {
    /// The block that it is for.
    pub block: BlockKey,
    /// The text.
    pub text: String,
}

/// What [`PASTE`] is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Paste {
    /// The block that it is for.
    pub block: BlockKey,
}

/// What [`NEXT`] answers.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wanted {
    /// The number that the reply names.
    pub id: u64,
    /// The block that it is for.
    pub block: BlockKey,
    /// The text to put on the clipboard. None: it is to be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<String>,
}

/// What [`REPLY`] is asked. With neither `text` nor `refused` the text was
/// copied.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reply {
    /// Of which [`Wanted`].
    pub id: u64,
    /// What is on the clipboard, for one that reads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Why not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<Refused>,
}

/// Why a client did not do it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refused {
    /// The person's config says no.
    Disabled,
    /// The person said no.
    Declined,
    /// It can't now. So is every word that a newer client has.
    #[serde(other)]
    Unavailable,
}

/// How much text there is, never the text.
struct Bytes<'a>(&'a str);

impl fmt::Debug for Bytes<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} bytes", self.0.len())
    }
}

impl fmt::Debug for Copied {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut copied = f.debug_struct("Copied");
        copied.field("block", &self.block);
        copied.field("text", &Bytes(&self.text)).finish()
    }
}

impl fmt::Debug for Wanted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut wanted = f.debug_struct("Wanted");
        wanted.field("id", &self.id).field("block", &self.block);
        let copy = self.copy.as_deref().map(Bytes);
        wanted.field("copy", &copy).finish()
    }
}

impl fmt::Debug for Reply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut reply = f.debug_struct("Reply");
        let text = self.text.as_deref().map(Bytes);
        reply.field("id", &self.id).field("text", &text);
        reply.field("refused", &self.refused).finish()
    }
}
