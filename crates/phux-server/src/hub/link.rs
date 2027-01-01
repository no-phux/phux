//! Hub outbound link supervisor (ADR-0007, ADR-0038).
//!
//! Under `phux server --hub` each enabled `HubEntry` gets one supervisor
//! (`run_link`) that dials the satellite like a remote consumer: QUIC or WS,
//! TLS 1.3 pinned by fingerprint plus the pairing bearer, re-read every
//! attempt so rotation needs no restart. `ssh://` runs the remote
//! `phux stdio-bridge` under `ssh -o BatchMode=yes` with a shell-free argv;
//! SSH authenticates, its exit is the drop, and its stderr becomes a bounded
//! tail. `inbound://` (ADR-0182) dials nothing: it waits for the satellite to
//! dial in and be adopted (`hub::adopt`).
//!
//! **Fail closed.** `plan_link` refuses a routable endpoint without both a
//! token file and a pin, and plaintext `ws://` to routable hosts; a refusal
//! (`LinkStatus::Refused`) is never retried. A satellite of another protocol
//! major (`LinkStatus::NeedsUpdating`) is dialed again when someone asks for
//! it, or after some minutes. Lost links redial with capped
//! backoff, reset only after `LINK_STABLE_AFTER` of uptime; while down, queued
//! requests fail fast with `SatelliteUnreachable`. Liveness is bounded by
//! `LINK_KEEPALIVE_INTERVAL`/`LINK_IDLE_TIMEOUT` on every transport and writes
//! by `LINK_SEND_TIMEOUT`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use phux_dial::{CertTrust, QuicDial, WsDial, WsTarget};
use phux_protocol::ids::SatelliteHost;
use phux_protocol::wire::framing::FramingError;
use tracing::info;

use super::{HubEntry, SatelliteTarget};

mod framing;
pub mod net;
mod net_conn;
mod net_io;
mod plan;
mod raw;
mod status;
mod writer;

use framing::{
    framing_loss_reason, read_length_prefixed, read_tail, ssh_exit_reason, ws_idle_error,
};
pub(crate) use net::{NetLinkConn, NetLinkReader, NetLinkTransport, NetLinkWriter};
use plan::read_link_token;
pub(crate) use plan::{DialSpec, plan_link, ssh_argv};
pub(crate) use raw::{RawReader, RawWriter, dial_raw};
pub use status::Backoff;
pub(crate) use status::LinkRefusal;
use writer::send_bounded;

/// First redial delay after a failure or a lost connection; shared by every
/// outbound link supervisor (hub links, uplinks, relay connectors).
pub(crate) const BACKOFF_BASE: Duration = Duration::from_millis(500);

/// Ceiling for the exponential redial delay.
pub(crate) const BACKOFF_CAP: Duration = Duration::from_secs(30);

/// Housekeeping tick (keepalive and pruning), the QUIC dialer's
/// `keep_alive_interval`.
const LINK_KEEPALIVE_INTERVAL: Duration = crate::transport::quic::KEEP_ALIVE;

/// Inbound-idle limit for WS links, QUIC's `max_idle_timeout`.
const LINK_IDLE_TIMEOUT: Duration = crate::transport::quic::IDLE_TIMEOUT;

/// Stall bound on any single write toward the satellite, so a partitioned
/// peer cannot wedge the supervisor loop.
const LINK_SEND_TIMEOUT: Duration = Duration::from_secs(10);

/// Uptime before the failure streak is forgotten. SSH auth failures surface
/// just after spawn, so resetting on establishment would hammer the remote
/// sshd at the base delay.
const LINK_STABLE_AFTER: Duration = Duration::from_secs(30);

/// Retained tail of the ssh child's stderr, which carries the remote
/// command's fd 2 for the link's life.
const SSH_STDERR_TAIL_MAX: usize = 8 * 1024;

/// A local task handle that aborts on drop (the stderr drainer).
#[derive(Debug)]
pub(crate) struct AbortOnDrop<T>(tokio::task::JoinHandle<T>);

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[cfg(test)]
mod tests;
