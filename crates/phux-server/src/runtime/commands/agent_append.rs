//! `AgentSession` verbs (ADR-0102, ADR-0103): spawn a session under a
//! Terminal parent, append to its stream, and bootstrap a consumer onto it.
//!
//! Stream-derived state ([`StreamEvidence`]) is forwarded to the parent
//! Terminal's arbiter, so existing `phux.agent/v1` consumers see it
//! unchanged.
