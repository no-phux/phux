//! Attach roles (ADR-0127, `docs/protocol.md#attach-and-output`): declared intent
//! projected onto the input lease.
//!
//! The lease (ADR-0033) stays the arbitration; this module remembers which
//! subscriptions are observe-only and turns a declared takeover into a
//! lease change, in the critical section that subscribes the connection.
