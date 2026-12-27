//! A kill's close, committed in the lock that admits it (`docs/protocol.md`).
//! The reply follows the commit, so the commit is the whole observable
//! teardown: the resource leaves the registry, its `pane_closed` is
//! journaled, and an emptied ephemeral session goes too. Only the process
//! outlives it, in its hangup grace ([`ServerState::end_exit_watch`]).
