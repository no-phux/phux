//! `phux ls -q`: names only, one per line, for `for s in $(phux ls -q)`.
//!
//! Bare: every session name, sorted. With SESSION: that session's pane ids
//! (`@N`). With `--all`: `HOST<TAB>SESSION` for every reachable machine.
//! Never collapsed, never decorated.
