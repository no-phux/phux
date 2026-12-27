//! The read-only `phux.whoami/v1` Global metadata key
//! (`docs/remote.md#who-can-do-what`, ADR-0106): answered from the asking
//! connection's own transport-stamped identity, never stored, and a client
//! write is refused. The serving user is every pane's user, so reporting it
//! changes nothing.

#[cfg(test)]
mod tests;
