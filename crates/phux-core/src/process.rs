//! Typed terminal process facts for `GET_TERMINAL_STATE`.
//!
//! Also a Terminal child's exit outcome. Pure data shared by producer and consumers; an unobtainable fact is
//! `None` (JSON `null`), never a guess.
//!
//! Privacy boundary: only the PTY's own child and the tty's foreground
//! process group are queried, and only the foreground's argv0 basename
//! leaves the server.

use serde::{Deserialize, Serialize};

/// `schema_version` stamped on the `GET_TERMINAL_STATE` JSON. Moves only
/// when a key is removed, renamed, or retyped.
pub const TERMINAL_STATE_SCHEMA_VERSION: u32 = 1;

/// How a Terminal's child process left: `status` for `_exit(n)`, `signal`
/// for a death by signal, both `None` when unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ExitOutcome {
    /// The code passed to `_exit(n)`, when the child exited normally.
    pub status: Option<i32>,
    /// The terminating signal number, when the child died by a signal.
    pub signal: Option<i32>,
}

impl ExitOutcome {
    /// Neither a code nor a signal is known.
    pub const UNKNOWN: Self = Self {
        status: None,
        signal: None,
    };

    /// A normal exit with `code`.
    #[must_use]
    pub const fn exited(code: i32) -> Self {
        Self {
            status: Some(code),
            signal: None,
        }
    }

    /// A death by signal number `signal`.
    #[must_use]
    pub const fn signaled(signal: i32) -> Self {
        Self {
            status: None,
            signal: Some(signal),
        }
    }
}

/// A process identity that survives pid reuse: pid (or pgid) plus kernel
/// start time. Equal fields name the same process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, schemars::JsonSchema, Deserialize)]
pub struct ProcessIdentity {
    /// The process id.
    pub pid: i32,
    /// Process start time in Unix milliseconds, or `None` when the kernel
    /// query failed. On Linux it carries up to 1 s of absolute error and is
    /// only comparable within one server's lifetime (boot time is read once).
    #[serde(default)]
    pub start_ms: Option<u64>,
}

/// The process group that owns the pane's tty right now — what the user is
/// interacting with, which is not necessarily the shell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, schemars::JsonSchema, Deserialize)]
pub struct ForegroundProcess {
    /// Foreground process group id (`tcgetpgrp` on the PTY master).
    pub pgid: i32,
    /// Start time of the group leader in Unix milliseconds, or `None`.
    #[serde(default)]
    pub start_ms: Option<u64>,
    /// The group leader's argv0 basename with a login-shell dash stripped
    /// (`-zsh` reads `zsh`). `None` when the argv query failed.
    #[serde(default)]
    pub name: Option<String>,
}

/// The pane's shell-integration state, derived from OSC-133 marks.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, schemars::JsonSchema, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum PromptState {
    /// No OSC-133 mark has been seen yet (or the shell has no integration).
    #[default]
    Unknown,
    /// The shell is showing a prompt or reading input (`A`, `B`, or `D`).
    AtPrompt,
    /// A command is executing (`C`).
    Running,
}

/// The prompt facet: the current [`PromptState`] and the exit code the
/// most recent `OSC 133 ; D` mark reported.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, schemars::JsonSchema, Deserialize,
)]
pub struct PromptFacet {
    /// Where the shell is in its prompt/command cycle.
    pub state: PromptState,
    /// Exit code from the last `D` mark, or `None` when no `D` carried one.
    #[serde(default)]
    pub last_exit_code: Option<i32>,
}

/// [`ProcessExit::reason`] for an exit observed as PTY EOF.
const EXIT_REASON_EXITED: &str = "exited";

/// The exit facet: how the child left and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, schemars::JsonSchema, Deserialize)]
pub struct ProcessExit {
    /// `_exit(n)` code, when the child exited normally.
    #[serde(default)]
    pub status: Option<i32>,
    /// Terminating signal number, when the child died by a signal.
    #[serde(default)]
    pub signal: Option<i32>,
    /// Why the resource is leaving, in the `RESOURCE_CLOSED` close-reason
    /// vocabulary. An open string: tolerate unknown values.
    pub reason: String,
    /// When the exit was observed, in Unix milliseconds.
    #[serde(default)]
    pub exited_at_ms: Option<u64>,
}

impl ProcessExit {
    /// An exit observed as PTY EOF with `outcome`, at `exited_at_ms`.
    #[must_use]
    pub fn observed(outcome: ExitOutcome, exited_at_ms: Option<u64>) -> Self {
        Self {
            status: outcome.status,
            signal: outcome.signal,
            reason: EXIT_REASON_EXITED.to_owned(),
            exited_at_ms,
        }
    }
}

/// The `process` object of the `GET_TERMINAL_STATE` JSON. Every key is
/// always present; `foreground` and `cwd` are `null` once the child exited.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, schemars::JsonSchema, Deserialize)]
pub struct TerminalProcessState {
    /// The PTY's own child (usually the shell), with its start time.
    #[serde(default)]
    pub child: Option<ProcessIdentity>,
    /// The tty's foreground process group.
    #[serde(default)]
    pub foreground: Option<ForegroundProcess>,
    /// The child's current working directory, from the kernel.
    #[serde(default)]
    pub cwd: Option<String>,
    /// OSC-133 prompt state.
    #[serde(default)]
    pub prompt: PromptFacet,
    /// How the child left, once it has.
    #[serde(default)]
    pub exit: Option<ProcessExit>,
    /// The child is a shell at its prompt: no program reads what is typed.
    /// Never on the wire.
    #[serde(skip)]
    pub at_prompt: bool,
    /// The program in front, if it is an agent for sure. Never on the wire.
    #[serde(skip)]
    pub agent: Option<AgentInFront>,
    /// The program in front is a shell that someone types into. Never on the
    /// wire.
    #[serde(skip)]
    pub shell_in_front: bool,
    /// What [`Self::agent`] is called, such as `claude`. Never on the wire.
    #[serde(skip)]
    pub agent_name: Option<String>,
}

/// An agent that has a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentInFront {
    /// Its process group.
    pub pgid: i32,
    /// When its process started, in a unit of the system's own.
    pub started: u64,
    /// It reads keys as they come, and not whole lines.
    pub reads_keys: bool,
}

impl AgentInFront {
    /// Whether both are one process.
    #[must_use]
    pub const fn is_same(self, other: Self) -> bool {
        self.pgid == other.pgid && self.started == other.started
    }
}

/// Most entries a [`PortsRecord`] carries: the lowest ports win, so a
/// program that opens thousands cannot grow the record without bound.
pub const MAX_LISTENING_PORTS: usize = 64;

/// The IP family of a [`ListeningPort`]'s socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PortFamily {
    /// An `AF_INET` socket.
    Ipv4,
    /// An `AF_INET6` socket. One bound to `::` usually accepts IPv4 too.
    Ipv6,
}

/// One TCP socket in `LISTEN` state that a process in a pane's tree holds.
///
/// One entry per distinct bound `(family, address, port)`: a server
/// listening on `0.0.0.0:3000` and `[::]:3000` is two entries, and workers
/// sharing one socket (a forked or `SO_REUSEPORT` pool) are one, naming the
/// lowest pid.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ListeningPort {
    /// The local TCP port.
    pub port: u16,
    /// The bound local address: `127.0.0.1` or `::1` is loopback only,
    /// `0.0.0.0` or `::` every interface.
    pub address: std::net::IpAddr,
    /// The socket's family. A v4-mapped address on an IPv6 socket keeps
    /// `ipv6`, so this is not always the address's own family.
    pub family: PortFamily,
    /// A process in the tree that held the socket when sampled (the lowest
    /// pid when several share it). The sample may be seconds old, so the
    /// pid may have exited or been reused: tell entries apart with it,
    /// never signal it.
    pub pid: i32,
}

impl ListeningPort {
    /// Whether only this host can connect: bound to a loopback address.
    #[must_use]
    pub fn is_loopback(&self) -> bool {
        match self.address {
            std::net::IpAddr::V4(v4) => v4.is_loopback(),
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
            }
        }
    }

    /// Whether every interface can connect: bound to the unspecified address.
    #[must_use]
    pub const fn is_any_interface(&self) -> bool {
        self.address.is_unspecified()
    }
}

/// The value of the server-owned `phux.ports/v1` Terminal record: the TCP
/// ports the pane's process tree listens on, sorted by port, family, then
/// address, at most [`MAX_LISTENING_PORTS`] of them.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PortsRecord {
    /// The listening sockets; empty when the tree listens on none.
    pub ports: Vec<ListeningPort>,
    /// There are more than fit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub more: bool,
}

impl PortsRecord {
    /// Sort `ports`, merge duplicates of one `(family, address, port)` onto
    /// the lowest pid, and keep the first [`MAX_LISTENING_PORTS`].
    #[must_use]
    pub fn normalized(mut ports: Vec<ListeningPort>) -> Self {
        ports.sort_by_key(|entry| (entry.port, entry.family, entry.address, entry.pid));
        ports.dedup_by_key(|entry| (entry.port, entry.family, entry.address));
        let more = ports.len() > MAX_LISTENING_PORTS;
        ports.truncate(MAX_LISTENING_PORTS);
        Self { ports, more }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Unobtainable facts serialize as explicit `null`, never as a missing
    /// key, so a consumer can tell "no answer" from "older producer".
    #[test]
    fn empty_state_serializes_every_key_as_null() {
        let json = serde_json::to_value(TerminalProcessState::default()).expect("serialize");
        for key in ["child", "foreground", "cwd", "exit"] {
            assert!(json[key].is_null(), "{key} must be null, got {json}");
        }
        assert_eq!(json["prompt"]["state"], "unknown");
        assert!(json["prompt"]["last_exit_code"].is_null());
    }

    fn port(port: u16, address: &str, pid: i32) -> ListeningPort {
        let address: std::net::IpAddr = address.parse().expect("address");
        let family = if address.is_ipv4() {
            PortFamily::Ipv4
        } else {
            PortFamily::Ipv6
        };
        ListeningPort {
            port,
            address,
            family,
            pid,
        }
    }

    /// The record's JSON is the contract `resource show` and `watch` print.
    #[test]
    fn a_ports_record_sorts_merges_shared_sockets_and_serializes_flat() {
        let record = PortsRecord::normalized(vec![
            port(5173, "::1", 40),
            port(3000, "0.0.0.0", 12),
            port(3000, "0.0.0.0", 9),
            port(3000, "::", 9),
        ]);
        let json = serde_json::to_value(&record).expect("serialize");
        assert_eq!(
            json,
            serde_json::json!({"ports": [
                {"port": 3000, "address": "0.0.0.0", "family": "ipv4", "pid": 9},
                {"port": 3000, "address": "::", "family": "ipv6", "pid": 9},
                {"port": 5173, "address": "::1", "family": "ipv6", "pid": 40},
            ]})
        );
        let back: PortsRecord = serde_json::from_value(json).expect("round-trips");
        assert_eq!(back, record);
        assert!(record.ports[2].is_loopback() && !record.ports[2].is_any_interface());
        assert!(record.ports[0].is_any_interface() && !record.ports[0].is_loopback());
        assert!(port(80, "::ffff:127.0.0.1", 1).is_loopback());
    }

    #[test]
    fn a_ports_record_keeps_only_the_lowest_ports() {
        let many = (0..100).map(|n| port(9000 - n, "127.0.0.1", 1)).collect();
        let record = PortsRecord::normalized(many);
        assert_eq!(record.ports.len(), MAX_LISTENING_PORTS);
        assert_eq!(record.ports[0].port, 8901);
    }
}
