//! Untracked file bytes, read through the checkout's directory descriptor.

use std::io::Read as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use super::{CheckoutError, Result, map_open};

/// An untracked entry's Git mode, up to `cap` bytes of it (a symlink's
/// target, not what it points at), and whether bytes were left unread. A
/// cut ends at the last whole line.
pub(super) fn read_entry(
    root: &Path,
    rel: &str,
    cap: usize,
) -> Result<(&'static str, Vec<u8>, bool)> {
    let parsed = phux_protocol::share::path::relative(rel)
        .map_err(|error| CheckoutError::InvalidPath(format!("{rel:?} {}", error.reason())))?;
    let file = match phux_beneath::open_file(root, &parsed) {
        Err(error) if error.kind() == phux_beneath::ErrorKind::Symlink => {
            let target =
                phux_beneath::read_link(root, &parsed).map_err(|error| map_open(rel, &error))?;
            return Ok(("120000", target, false));
        }
        opened => opened.map_err(|error| map_open(rel, &error))?,
    };
    let meta = file
        .metadata()
        .map_err(|error| super::io_error(&format!("Could not read {rel}"), &error))?;
    if !meta.is_file() {
        return Err(CheckoutError::NotFound(format!("{rel} does not exist")));
    }
    let mode = if meta.permissions().mode() & 0o100 == 0 {
        "100644"
    } else {
        "100755"
    };
    let mut bytes = Vec::new();
    file.take(u64::try_from(cap).unwrap_or(u64::MAX))
        .read_to_end(&mut bytes)
        .map_err(|error| super::io_error(&format!("Could not read {rel}"), &error))?;
    let cut = meta.len() > bytes.len() as u64;
    if cut {
        let end = bytes
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map_or(0, |i| i + 1);
        bytes.truncate(end);
    }
    Ok((mode, bytes, cut))
}
