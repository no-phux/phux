//! Open a [`RelPath`](phux_protocol::share::path::RelPath) from a directory
//! descriptor, one component at a time, with `openat(O_NOFOLLOW)`.
//!
//! The lexical check lives in [`phux_protocol::share::path`]. This crate is
//! the Unix walk and the atomic write. There is no `openat2` path. A
//! non-Unix build has no operations.

#![cfg_attr(not(unix), forbid(unsafe_code))]
#![deny(missing_docs)]
#![allow(
    clippy::redundant_pub_crate,
    reason = "helpers stay `pub(crate)` for sibling modules; `unreachable_pub` rejects plain `pub` in a private module"
)]

mod error;

#[cfg(unix)]
mod fd;

pub use error::{Error, ErrorKind};

#[cfg(unix)]
pub use fd::{
    Found, Written, list, list_share, open_dir, open_file, open_nofollow_absolute, read_link,
    share_root_walks, sweep_orphan_temps, sweep_share_root, walk, with_share_io, write_file,
};
