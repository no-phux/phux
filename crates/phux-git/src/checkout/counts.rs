//! Line counts of the changes in a checkout.

use std::io::Read as _;

use super::parse::{Counts, is_binary, line_count};
use super::path::checked;
use super::{Checkout, MAX_LISTING_OUTPUT, MAX_TEXT_BYTES};

impl Checkout {
    /// `(added, deleted, binary)` per destination path.
    pub(super) fn numstat(&self, cached: bool) -> Counts {
        let mut args = vec!["diff", "--numstat", "-z", "--no-ext-diff", "--no-textconv"];
        if cached {
            args.push("--cached");
        }
        match self.git(&args, MAX_LISTING_OUTPUT) {
            Ok(out) if out.status.success() => Counts::parse(&out.stdout, out.truncated),
            _ => Counts::default(),
        }
    }

    /// Line counts for a small untracked text file.
    pub(super) fn count_untracked(&self, path: &str) -> Option<(Option<u32>, Option<u32>, bool)> {
        let parsed = checked(path).ok()?;
        let file = phux_beneath::open_file(&self.root, &parsed).ok()?;
        let meta = file.metadata().ok()?;
        if !meta.is_file() || meta.len() > MAX_TEXT_BYTES as u64 {
            return None;
        }
        let mut bytes = Vec::new();
        file.take(MAX_TEXT_BYTES as u64)
            .read_to_end(&mut bytes)
            .ok()?;
        if is_binary(&bytes) {
            return Some((None, None, true));
        }
        Some((Some(line_count(&bytes)), Some(0), false))
    }
}
