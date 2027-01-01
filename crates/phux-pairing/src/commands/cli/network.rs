//! `phux policy` and `phux relay`.

use usage::Args;

use super::JsonOpt;
use crate::commands::relay;

/// Show what this machine's administrator turned off
///
/// Reads the machine policy at `/etc/phux/policy.toml`, which only root
/// can write and no user config overrides, and prints each feature it
/// covers as allowed or locked, with the key that locked it and who
/// manages the machine. Exits 1 when the file cannot be trusted (not owned
/// by root, or writable by other users), which locks every feature, and
/// prints the command that fixes it. Needs no server.
#[derive(Debug, Args)]
#[usage(
    example = "phux policy",
    example = "phux policy --json",
    example = "phux policy show --explain --transport ws --host build.corp.example"
)]
pub struct PolicyArgs {
    /// Show the effective policy (default).
    #[usage(value_name = "show")]
    pub action: Option<String>,
    /// Explain each source and decisions for this destination without connecting.
    #[usage(long)]
    pub explain: bool,
    /// Limit the decision to one transport or share.
    #[usage(long, value_name = "NAME")]
    pub transport: Option<String>,
    /// Evaluate incoming traffic instead of a dial.
    #[usage(long)]
    pub listen: bool,
    /// Original destination before DNS resolution.
    #[usage(long, value_name = "NAME")]
    pub host: Option<String>,
    /// Peer address for CIDR and relay checks.
    #[usage(long, value_name = "IP:PORT")]
    pub peer: Option<std::net::SocketAddr>,
    #[usage(flatten)]
    pub json: JsonOpt,
}

/// Run a relay, enroll routes, or connect a server to one
///
/// The relay is a separate rendezvous process for reaching a phux server
/// that cannot accept inbound connections: the server dials out and
/// registers a tunnel for a named route, consumers dial in naming that
/// route, and the relay splices the two as opaque bytes. `run` serves,
/// `pair` enrolls a route and mints its token, and `connect` hands that
/// token to the server's `[[connector]]`.
#[derive(Debug, Args)]
#[usage(
    example = "phux relay run --listen 0.0.0.0:7443",
    example = "phux relay pair --route studio",
    example = "phux relay connect relay.example.com:7443"
)]
pub struct RelayArgs {
    #[usage(subcommand)]
    pub action: relay::RelayAction,
}
