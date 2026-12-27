//! A pane's process reaches the clipboard of the person typing into it
//! (`CLIPBOARD_COPY`, `CLIPBOARD_PASTE`, `CLIPBOARD_REFUSE`, behind
//! `features_ext2.CLIPBOARD`; `phux_protocol::clipboard`).
//!
//! One client hears of a request: the one a link request goes to
//! ([`super::open_url`]), if it offered `CLIPBOARD`. A paste waits in
//! `ServerState`, one per pane, for that client's `CLIPBOARD_REPLY` or
//! `CLIPBOARD_REFUSE`.

#[cfg(test)]
#[path = "clipboard_tests.rs"]
mod tests;
