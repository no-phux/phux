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
    FileStat, Found, NodeKind, StagedWrite, Written, ensure_parent, list, list_share, open_child,
    open_dir, open_file, open_nofollow_absolute, open_parent, private_dir, read_at, read_link,
    remove_dir, rename_at, rename_new_at, share_root_walks, stage_in_parent, stat_fd, stat_name,
    sweep_orphan_temps, sweep_share_root, unlink_name, walk, with_share_io, write_file,
};
