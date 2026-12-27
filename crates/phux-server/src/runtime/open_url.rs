//! Opening a pane's link on the machine of the person typing into it
//! (`OPEN_URL`, `OPEN_URL_REPLY`, behind `features_ext.OPEN_URL`;
//! `docs/ssh.md#opening-links`).
//!
//! One client hears of a request: the attached one that last typed into the
//! pane, if it can write there and offered `OPEN_URL` at `HELLO`. The table
//! lives in `ServerState`, so each step is one lock.

#[cfg(test)]
#[path = "open_url_tests.rs"]
mod tests;
