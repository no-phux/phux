//! The server's registry of forwards' listeners (`FORWARD_LISTEN`,
//! `FORWARD_ANNOUNCE`, `FORWARD_LIST`, `FORWARD_STOP`, behind
//! `features_ext2.FORWARD_REGISTRY`; `docs/ssh.md#forwarding-a-port`).
//!
//! It lives in `ServerState`, so every connection lists and stops the same
//! listeners in one lock. A server listener (`-R`) is registered with the
//! token that stops its accept tasks and the [`Traffic`] its forwards count
//! into; a client's own listener (`-L`) is only a record. Ids are never
//! reused within a server process.

/// The longest prefix of `text` within `max` bytes, on a character boundary.
pub(crate) fn shorten(text: &str, max: usize) -> &str {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// How many owners are owed a notice now.
#[cfg(test)]
pub(super) fn owed_owners(state: &SharedState) -> usize {
    state.with(|s| s.forward_registry().owed.len())
}

#[cfg(test)]
#[path = "registry_tests.rs"]
mod tests;
