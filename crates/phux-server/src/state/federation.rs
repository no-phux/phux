//! Hub-only state (ADR-0007): the satellite table, relays, and link
//! supervisors; what each satellite advertised; the satellite spawn ledger
//! (ADR-0109); and the hub-side satellite input leases.
//!
//! The table, relays, and links are installed together at startup and are
//! `None` exactly when the server is not a hub; a registry reload swaps the
//! table in place. The federation protocol lives in the runtime and
//! [`crate::hub`]. Satellite-side uplinks stay on [`super::ServerState`].
//! Everything here is sync.

mod leases;
mod spawns;
