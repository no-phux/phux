//! Telling one state of a checkout or a file from another.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::os::unix::fs::MetadataExt as _;
use std::path::Path;

use super::{Checkout, CheckoutError, MAX_ENTRIES, MAX_LISTING_OUTPUT, STATUS};
use crate::checkout::parse::complete_records;
use crate::status::parse_status;

/// Another text once something was written: in the checkout containing `cwd`,
/// or in `file`, from `cwd` unless absolute. Only good to compare with one of
/// the same server.
#[must_use]
pub fn stamp(cwd: Option<&Path>, file: Option<&Path>) -> String {
    let mut state = DefaultHasher::new();
    match (file, cwd) {
        (Some(file), None) => hash_file(file, true, &mut state),
        (Some(file), Some(cwd)) => hash_file(&cwd.join(file), true, &mut state),
        (None, Some(cwd)) => hash_checkout(cwd, &mut state),
        (None, None) => {}
    }
    format!("{:016x}", state.finish())
}

/// A folder without a checkout, or a Git that fails, has a state too.
fn hash_checkout(cwd: &Path, state: &mut DefaultHasher) {
    let read = Checkout::open(cwd).and_then(|checkout| {
        let out = checkout.git_ok(&STATUS, MAX_LISTING_OUTPUT)?;
        Ok((checkout, out))
    });
    let (checkout, out) = match read {
        Ok(read) => read,
        Err(CheckoutError::NotARepository) => return cwd.hash(state),
        Err(error) => return error.to_string().hash(state),
    };
    checkout.root.hash(state);
    out.stdout.hash(state);
    // The listing is the same after a second edit of the same file.
    let status = parse_status(&complete_records(&out));
    for entry in status.entries.iter().take(MAX_ENTRIES) {
        hash_file(&checkout.root.join(&entry.path), false, state);
    }
}

fn hash_file(path: &Path, follow: bool, state: &mut DefaultHasher) {
    let read = if follow {
        path.metadata()
    } else {
        path.symlink_metadata()
    };
    read.ok()
        .map(|file| (file.ino(), file.len(), file.mtime(), file.mtime_nsec()))
        .hash(state);
}
