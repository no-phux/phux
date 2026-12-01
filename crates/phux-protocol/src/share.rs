//! Folder-scoped share grants.
//!
//! A [`ShareScope`] names one share folder and nothing else. It is not a
//! terminal scope: it carries none of the verbs a
//! [`crate::scope::TerminalScopeSet`] understands, and this module has no
//! conversion into one. The canonical bytes are strict, in the spirit of
//! [`crate::scope`]: truncated, trailing, unknown-tag, or non-minimal input
//! is refused, never normalized.
//!
//! The registry spelling is `read@share:NAME[/prefix]` or
//! `rw@share:NAME[/prefix]`. `NAME` is 1 to 64 bytes of `a-z`, `0-9`, and
//! `-`. The prefix is a relative path inside that folder.
//!
//! [`SharePath`] is the one exported path type. [`SharePath::covers`] is the
//! boundary: a prefix `a` covers `a` and `a/...`, and does not cover `A`,
//! `ab`, or `ab/x`. An empty prefix covers the whole folder.

mod path;
mod scope;

pub use scope::{
    MAX_SHARE_NAME_BYTES, MAX_SHARE_PREFIX_BYTES, ShareAccess, ShareError, ShareGrammarError,
    ShareName, SharePath, ShareScope,
};
