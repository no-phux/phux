//! Wire-level contract for acknowledged input delivery (ADR-0053, ADR-0076).
//!
//! Not `phux_client::testkit`: that server advertises no features and acks
//! every command, so it can neither offer `ACKNOWLEDGED_INPUT` nor script an
//! `APPLY_INPUT` refusal. This one does both and records every submit's
//! operation id, so idempotency is read off the wire.

mod quiet;
mod session;
