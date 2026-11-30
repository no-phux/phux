//! Paths that stay inside one directory.
//!
//! [`relative`] accepts only a non-empty slash-separated path of plain
//! components. It refuses `..`, a leading `/`, `a//b`, `a/./b`, a trailing
//! `/`, NUL, and any component that names `.git`. It does not rewrite the
//! path into a normal form.
//!
//! The `fd` feature, on Unix, opens that path from a directory descriptor
//! one component at a time with `openat(O_NOFOLLOW)`. That is the only
//! walk: there is no `openat2` path. [`walk`] takes a [`RelPath`] that
//! [`relative`] already checked.

#![cfg_attr(not(feature = "fd"), forbid(unsafe_code))]
#![deny(missing_docs)]
#![allow(
    clippy::redundant_pub_crate,
    reason = "helpers stay `pub(crate)` for sibling modules; `unreachable_pub` rejects plain `pub` in a private module"
)]

mod error;
mod lexical;
mod share_path;

#[cfg(all(unix, feature = "fd"))]
mod fd;

pub use error::{Error, ErrorKind};
pub use lexical::{MAX_PATH_BYTES, RelPath, is_dotgit, relative};
pub use share_path::{SharePath, both_contained, validate_share_root};

#[cfg(all(unix, feature = "fd"))]
pub use fd::{
    Found, Written, list, open_dir, open_file, open_nofollow_absolute, read_link, walk, write_file,
};
