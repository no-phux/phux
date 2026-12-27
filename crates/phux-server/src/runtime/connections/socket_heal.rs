//! Rebind the UDS path when its socket file disappears under a live server.
//!
//! A listener keeps accepting on its inode after the path is unlinked (a tmp
//! cleaner, an `rm`, a pre-lock server's stale reap), so every pane becomes
//! unreachable by path. While the path stays absent, bind a fresh listener
//! there and serve it beside the original, which keeps its connected clients.
