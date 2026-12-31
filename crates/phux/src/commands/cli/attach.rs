//! The `Sessions` verbs that attach to and detach from a session.

use crate::commands::{JsonOpt, RecOpts, RemoteOpt};
use usage::Args;

/// Attach to a session, here or on a registered host
///
/// Interactive: requires a TTY. With no name, attaches to the
/// most-recently-focused session, starting a server if none is running.
/// Attach never creates a session on a running server (`phux new NAME`
/// does). A name registered with `phux host add` dials that host instead
/// of the local session of the same name; `--socket` forces the local one.
#[derive(Debug, Args)]
#[usage(
    example = "phux attach",
    example = "phux attach work",
    example = "phux attach --remote me@mini",
    example = "phux attach --viewer work"
)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent CLI switch"
)]
pub(crate) struct AttachArgs {
    /// Session name, or a target in it: `@N`, `NAME:TAB`, a `phux://` link.
    ///
    /// Omit to attach to the most-recently-focused session.
    #[usage(complete = crate::commands::completers::targets)]
    pub(crate) session: Option<String>,

    /// Attach over QUIC to a remote `phux server --quic` listener at this
    /// `HOST:PORT` instead of the local Unix socket. Any non-loopback
    /// address requires `--cert-fingerprint`.
    #[usage(
        long,
        value_name = "HOST:PORT",
        group = "remote_transport",
        help_heading = "Direct dial"
    )]
    pub(crate) quic: Option<String>,

    /// Attach over WebSocket to a `phux server --listen` endpoint:
    /// `ws://HOST:PORT` for loopback, or `wss://HOST:PORT` with `--token`
    /// and `--cert-fingerprint`. The TCP fallback when UDP is blocked.
    #[usage(
        long,
        value_name = "URL",
        group = "remote_transport",
        help_heading = "Direct dial"
    )]
    pub(crate) ws: Option<String>,

    /// Bearer pairing token (hex) minted by `phux pair`. Requires `--quic`
    /// or `--ws`.
    // No parser-level `requires("--quic", "--ws")`: usage-rs treats that
    // as all-of, which rejected a single transport. The any-of rule is
    // enforced in `run_attach` (exit 2), matching `phux logs -f`.
    #[usage(long, help_heading = "Direct dial")]
    pub(crate) token: Option<String>,

    /// Pin the QUIC server's certificate by its SHA-256 fingerprint (the
    /// value `phux pair` prints). Required to dial any non-loopback
    /// `--quic`/`--ws wss://` address. Requires `--quic` or `--ws`.
    #[usage(long, value_name = "FP", help_heading = "Direct dial")]
    pub(crate) cert_fingerprint: Option<String>,

    /// TLS server name (SNI) to offer the remote listener. With `--quic`
    /// it names a relay route and `--ca-fingerprint` is required.
    /// WebSocket defaults to the URL host. Requires `--quic` or `--ws`.
    #[usage(long, value_name = "NAME", help_heading = "Direct dial")]
    pub(crate) tls_server_name: Option<String>,

    /// The certificate authority of the server behind a relay route
    /// (`sha256:` and 64 hex digits, as `phux pair --relay-route` prints).
    /// Requires `--quic` and `--tls-server-name`.
    #[usage(long, value_name = "SHA256", help_heading = "Direct dial")]
    pub(crate) ca_fingerprint: Option<String>,

    /// Attach to a phux server on another machine, ssh-style: `--remote
    /// me@mini`. An unregistered host is paired first (over `--code`, or
    /// over ssh) and registered, so later attaches dial QUIC directly.
    /// PORT defaults to 8788.
    #[usage(
        long,
        value_name = "HOST",
        complete = crate::commands::completers::hosts,
        conflicts("--quic", "--ws", "--ssh"),
        help_heading = "Remote host"
    )]
    pub(crate) remote: Option<String>,

    /// Pair `--remote` from a `https://phux.sh/connect?...` link, as
    /// `phux pair` prints, instead of over ssh. Quote it: it contains `&`.
    #[usage(
        long,
        value_name = "LINK",
        requires("--remote"),
        help_heading = "Remote host"
    )]
    pub(crate) code: Option<String>,

    /// Never shell out to ssh for `--remote`. An unregistered host is
    /// refused with its remedies named instead of paired.
    #[usage(long, requires("--remote"), help_heading = "Remote host")]
    pub(crate) no_enroll: bool,

    /// Attach mosh-style over ssh: run `phux bootstrap` on the host, which
    /// opens a QUIC listener for this attach alone, then dial it directly.
    /// The host needs `[policy] mode = "paired"` and an enrolled client
    /// certificate; otherwise the client attaches through ssh itself.
    #[usage(
        long,
        value_name = "[USER@]HOST",
        conflicts("--quic", "--ws", "--remote"),
        help_heading = "Remote host"
    )]
    pub(crate) ssh: Option<String>,

    /// The `phux` to run on the `--ssh` host, for when a non-interactive
    /// ssh shell's `PATH` does not find it (a Homebrew or Nix install).
    #[usage(
        long,
        value_name = "PATH",
        requires("--ssh"),
        default = "phux",
        help_heading = "Remote host"
    )]
    pub(crate) remote_phux: String,

    /// Bind the `--ssh` host's listener to a UDP port in this inclusive
    /// range, e.g. `60000-61000`, so one firewall rule covers every
    /// attach. Any free port by default.
    #[usage(
        long,
        value_name = "MIN-MAX",
        requires("--ssh"),
        help_heading = "Remote host"
    )]
    pub(crate) udp_ports: Option<String>,

    /// Attach as a viewer: watch every pane, type into none. Your viewport
    /// still sizes the panes.
    #[usage(long, conflicts("--take"), help_heading = "Attach role")]
    pub(crate) viewer: bool,

    /// Attach and take the input lease of every pane this attach opens.
    /// The `give-input` key or a detach hands it back.
    #[usage(long, conflicts("--viewer"), help_heading = "Attach role")]
    pub(crate) take: bool,

    /// Lock this client's view size: while it is attached, other clients
    /// see its panes letterboxed or cropped instead of resizing them.
    /// `defaults.lock-size = true` makes it the default; the palette's
    /// "Unlock view size" releases it.
    #[usage(long, help_heading = "Attach role")]
    pub(crate) lock_size: bool,

    /// Tee this attach's composited output to a recording.
    #[usage(flatten, next_help_heading = "Recording")]
    pub(crate) rec: RecOpts,
}

/// Detach clients from a session
///
/// With `SESSION`, detaches every client attached to that session; with no
/// argument, every attached client on the server. Each client's TUI exits
/// cleanly.
#[derive(Debug, Args)]
#[usage(example = "phux detach work", example = "phux detach --yes")]
pub(crate) struct DetachArgs {
    /// Session to detach clients from. Omit to detach every attached
    /// client on the server.
    #[usage(complete = crate::commands::completers::sessions)]
    pub(crate) session: Option<String>,

    /// Detach without asking. Without it, `phux detach` asks on a terminal
    /// and refuses with exit 2 when stdin is not one.
    #[usage(long)]
    pub(crate) yes: bool,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,

    #[usage(flatten)]
    pub(crate) remote: RemoteOpt,
}
