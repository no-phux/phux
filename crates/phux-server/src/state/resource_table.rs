//! The per-resource engine table: every map keyed on a live resource, plus
//! the `JoinSet` owning the engine futures.
//!
//! Entries appear when a spawned engine is registered and go at reap. The
//! table is kind-agnostic (it never looks inside a facet) and owns only
//! bookkeeping: wire-id minting and metadata cleanup stay on
//! `ServerState`. Everything is `pub(super)` and sync.

mod pumps;
