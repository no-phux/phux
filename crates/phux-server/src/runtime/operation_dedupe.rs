//! The shared operation dedupe record (ADR-0053, ADR-0126).
//!
//! A client-drawn 16-byte id binds to a request digest, then its outcome: a
//! same-payload repeat answers the original, another payload is refused. Ten
//! minutes, 65,536 live ids, per incarnation; a full store refuses new ids
//! rather than evicting live ones. Shared across the runtime, input lane, and
//! waiter.

#[cfg(test)]
mod tests;
