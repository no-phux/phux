//! The local input-lease ledger (ADR-0033, "take the wheel"): who owns
//! keystroke delivery to a local pane. The hub-side satellite ledger lives
//! in [`super::federation`].
//!
//! Both clear together on the holder's detach
//! (`ServerState::release_all_input_leases`); a stranded entry leaves a pane
//! nobody can type into. A lease taken with a TTL belongs to the taker's
//! principal instead and outlives the connection that took it. The protocol around the ledger (relays, `Seized`
//! and `Released` notifications) lives in the runtime, behind `ServerState`
//! accessors. Everything here is `pub(super)` and sync.
