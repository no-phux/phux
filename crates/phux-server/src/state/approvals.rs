//! Held actions awaiting approval (ADR-0128, `docs/agents.md#safety`):
//! the pending table, its server-owned `phux.approval/v1/<id>`
//! records, and the two journaled events.
//!
//! Opening, deciding, expiring, and withdrawing an approval each run in one
//! critical section of the state lock, so the table, the record, and the
//! event always agree. Whichever of them takes an id from the table first is
//! the only one that ends it: that is what makes an approval single-use.
