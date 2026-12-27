//! `AGENT_SESSION_ENDPOINT`: the provider endpoint of one local agent
//! session (`docs/protocol-files.md#agent-provider-endpoints`).
//!
//! The dispatch guard already required `INPUT` on the session's parent
//! Terminal and on the server. This reads, for the program in that
//! Terminal, the registration file its provider's manifest names
//! ([`phux_agent_rules::endpoint`]) under the program's own `HOME` and
//! directories, and answers a loopback URL with its credential or a typed
//! refusal. Nothing here logs, traces, or audits the credential: the answer
//! leaves only as the reply, whose `Debug` is redacted.

#[cfg(test)]
#[path = "agent_endpoint_tests.rs"]
mod tests;
