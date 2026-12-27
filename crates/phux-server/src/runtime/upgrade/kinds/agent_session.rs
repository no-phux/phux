//! Carrying agent sessions across a graceful upgrade (ADR-0032): sealing their
//! streams at the cut, rolling that back if the upgrade fails, and rebuilding
//! each engine in the resumed image. Dropping what [`begin`] returns unseals
//! the sessions; a successful re-exec replaces the process instead.
