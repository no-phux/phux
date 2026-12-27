//! Per-resource agent ledgers, shared by the apps that host agents: the
//! pending-question detector (ADR-0046 §D), keyed by core id, and the
//! `phux.agent/v1` record arbiter (§E), keyed by wire id. They live in an
//! app slot of [`ServerState`], which drops both when a resource is reaped.
