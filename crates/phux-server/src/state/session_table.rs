//! The organization registry and its per-session ledgers: last-touch order
//! (for `AttachTarget::Last`), the two `defaults.cwd-inheritance` ledgers,
//! and the sessions a commit deleted whose clients still await a detach.
//! Records change only through [`super::ServerState::commit`]; this table
//! holds what is not a record. Everything is `pub(super)` and sync.
