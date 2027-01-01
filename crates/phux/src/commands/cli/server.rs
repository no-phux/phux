//! `phux server`, `phux relay`, and `phux service`.

use crate::commands::{JsonOpt, relay};
use usage::{Args, Subcommands};

/// Run a server in the foreground
///
/// Binds a Unix domain socket, pre-seeds a session whose first pane runs
/// the user's `$SHELL`, and serves clients until Ctrl-C.
///
/// This is a phux 2.0 server, unless `--socket` or `PHUX_SOCKET` names a
/// `phux.sock`: that is a 1.x one. A command of 1.x that is gone in 2.0
/// says what to do instead.
#[allow(
    clippy::struct_excessive_bools,
    reason = "one independent CLI flag per bool, as the verb declares them"
)]
#[derive(Debug, Args)]
#[usage(
    example = "phux server",
    example = "phux server --log-level debug",
    example = "phux server --ensure",
    example = "phux server --quic 0.0.0.0:8788",
    after_help = "See also: `phux service` keeps a server running across logout and reboot."
)]
pub(crate) struct ServerArgs {
    #[usage(subcommand)]
    pub(crate) action: Option<ServerAction>,

    /// Ensure the selected local socket accepts, then exit without a TUI.
    /// Reuses a live server or starts one, within 10 seconds. Exits 0 only
    /// after a successful socket connection.
    #[usage(
        long,
        conflicts(
            "--session",
            "--listen",
            "--quic",
            "--webtransport",
            "--connect",
            "--hub",
            "--exit-after-idle"
        )
    )]
    pub(crate) ensure: bool,

    /// Emit the stable coordinator-availability result document.
    /// On failure, stdout stays empty and stderr carries one JSON error
    /// object. Requires `--ensure`.
    #[usage(flatten)]
    pub(crate) json: JsonOpt,

    /// Set the minimum server log level, overriding `RUST_LOG`.
    #[usage(
        long,
        value_name = "LEVEL",
        choices("off", "error", "warn", "info", "debug", "trace"),
        conflicts("--ensure")
    )]
    pub(crate) log_level: Option<tracing::level_filters::LevelFilter>,

    /// Name of the pre-seeded session. Matches what
    /// `phux attach <name>` will request. A 2.0 server seeds none when it has
    /// sessions from before.
    #[usage(long, default = "default")]
    pub(crate) session: String,

    /// Start with no pre-seeded session.
    #[usage(long, hide, conflicts("--seed-command"))]
    pub(crate) no_seed: bool,

    /// Also accept WebSocket clients on this `HOST:PORT` (the UDS stays
    /// on). Needs `[policy] mode = "paired"`; a routable address also
    /// requires a `phux pair` token. Overrides `$PHUX_WS_ADDR`.
    #[usage(long, value_name = "HOST:PORT")]
    pub(crate) listen: Option<std::net::SocketAddr>,

    /// Also accept QUIC clients on this `HOST:PORT` (the UDS stays on).
    /// Needs `[policy] mode = "paired"`; a routable address also requires
    /// a `phux pair` token. Overrides `$PHUX_QUIC_ADDR`.
    #[usage(long, value_name = "HOST:PORT")]
    pub(crate) quic: Option<std::net::SocketAddr>,

    /// Removed: the WebTransport listener is gone. Still parsed, and
    /// ignored with a warning, because a server from before the removal
    /// re-execs its replacement with this flag on a hot upgrade.
    #[usage(long, hide, value_name = "HOST:PORT")]
    pub(crate) webtransport: Option<std::net::SocketAddr>,

    /// Dial one relay outbound on `HOST:PORT`, using a matching
    /// `[[connector]]` entry's token file and certificate pin. Needs
    /// `[policy] mode = "paired"`. Without this flag, every configured
    /// connector is supervised.
    #[usage(long, value_name = "HOST:PORT")]
    pub(crate) connect: Option<String>,

    /// Run as a hub: dial and keep one outbound link to each enabled
    /// `[[satellites]]` machine in `config.toml`. A malformed endpoint or
    /// a duplicate machine name fails startup.
    #[usage(long)]
    pub(crate) hub: bool,

    /// Exit once no client has been connected for this long (1s to 24h; a
    /// bare number is seconds), even if panes are still running, counted
    /// from startup. For ephemeral test or CI servers. Without it the
    /// server lives until its last pane is gone.
    #[usage(long = "exit-after-idle", value_name = "DURATION")]
    pub(crate) exit_after_idle: Option<
        crate::commands::duration::DurationArg<
            crate::commands::duration::Secs,
            1_000,
            { crate::commands::duration::DAY_MS },
        >,
    >,

    /// Of phux 1.x: phux 2.0 keeps its sessions itself. Only a service that
    /// was installed before may still give it, and nothing comes of it.
    #[usage(long, value_name = "PATH", conflicts("--ensure"))]
    pub(crate) autosave: Option<std::path::PathBuf>,

    /// Detach from the controlling terminal via `setsid(2)` before
    /// binding. Set by the auto-spawn path.
    #[usage(long, hide, conflicts("--ensure"))]
    pub(crate) daemonize: bool,

    /// Run this command (via `$SHELL -c`) as the pre-seeded session's
    /// initial program instead of a bare shell.
    #[usage(long, hide, conflicts("--ensure"))]
    pub(crate) seed_command: Option<String>,

    /// Start the pre-seeded session's first pane in this directory: the
    /// auto-spawn path passes the launching client's cwd, so bare `phux`
    /// opens where it ran. `defaults.fixed-start-dir` still wins.
    #[usage(long, hide, conflicts("--ensure"))]
    pub(crate) seed_cwd: Option<std::path::PathBuf>,

    /// Graceful-upgrade resume from the handoff state on this inherited
    /// descriptor. Set by the upgrade re-exec; never passed by hand.
    #[usage(long, hide, conflicts("--ensure"))]
    pub(crate) resume: Option<std::os::fd::RawFd>,
}

impl ServerArgs {
    pub(crate) fn effective_log_level(&self) -> Option<tracing::level_filters::LevelFilter> {
        if let Some(level) = self.log_level {
            return Some(level);
        }
        self.resume?;
        std::env::var(phux_resource::handoff_env::LOG_LEVEL_ENV)
            .ok()?
            .parse()
            .ok()
    }
}

/// `phux server <action>`: the running server's grants, and restarting it.
#[derive(Debug, Subcommands)]
pub(crate) enum ServerAction {
    /// Show the macOS privacy grants the running server holds
    ///
    /// macOS charges every program in a pane to the server, so Full Disk
    /// Access, Screen Recording and Accessibility are the server's to hold.
    /// Lists each as `granted`, `denied`, `not_determined` or `unknown`,
    /// plus the program macOS charges them to. Probing never prompts and
    /// does not start a server.
    Permissions {
        #[usage(flatten)]
        json: JsonOpt,

        /// Open SERVICE's pane in System Settings and print the path to
        /// add there: the `phux Server` bundle through its `Current` link,
        /// or the app macOS charges the server to. Works without a server.
        #[usage(long, value_enum, value_name = "SERVICE")]
        open: Option<crate::commands::server::PrivacyService>,

        /// Print what macOS lets this very process do. The server starts it
        /// to ask, since macOS never tells a process of a later grant.
        #[usage(long, hide)]
        itself: bool,
    },

    /// Stop the server and start it again, then relaunch its panes
    ///
    /// Restarts through the `phux service` unit when one supervises the
    /// server, so it keeps the unit's arguments (`--hub`, listeners);
    /// otherwise starts it the way any `phux` command would. The new server
    /// relaunches the panes the stop ended, as `phux restore` does: shells
    /// start again, and any other command waits until you press Enter in
    /// its pane. Programs that start again are what applies a macOS
    /// permission granted while the server ran.
    Restart {
        #[usage(flatten)]
        json: JsonOpt,
    },

    /// Put a backup in the place of a damaged store (phux 2.0)
    ///
    /// A 2.0 server copies its sessions each day and keeps the last three
    /// copies. When its store is damaged it does not start, and this puts
    /// the newest copy back; what was done since is lost. The server must
    /// not run. The files it replaces stay beside the new ones, under a
    /// name with `replaced` in it.
    Restore {
        /// Take this backup, not the newest, whichever server it is of.
        #[usage(long, value_name = "FILE")]
        from: Option<std::path::PathBuf>,

        /// Begin with no sessions, not with a backup. Computers that are
        /// linked to this one see it as a new computer.
        #[usage(long, conflicts("--from"))]
        empty: bool,

        /// Take the sessions of phux 1.x again, as the first start of a 2.0
        /// server does.
        #[usage(long, conflicts("--from", "--empty"))]
        from_1x: bool,

        /// Replace the store without asking.
        #[usage(long, short = 'y')]
        yes: bool,

        #[usage(flatten)]
        json: JsonOpt,
    },

    /// Stop the server, which ends every program in it
    ///
    /// Names the sessions and counts the programs that end, then asks;
    /// `--yes` stops at once. The sessions themselves stay in the server's
    /// store: the next start relaunches them (`restore.on-start`). A
    /// `phux service` unit does not start the server again by itself.
    Stop {
        /// Stop without asking.
        #[usage(long, short = 'y')]
        yes: bool,

        #[usage(flatten)]
        json: JsonOpt,
    },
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
pub(crate) struct RelayArgs {
    #[usage(subcommand)]
    pub(crate) action: relay::RelayAction,
}

/// Keep a server running across logout and reboot
///
/// Generates this host's per-user service unit (a `launchd` `LaunchAgent`
/// on macOS, a systemd user unit on Linux) so a rebooted host comes back
/// with a server. A restarted server keeps its sessions; `phux restore`
/// relaunches their processes.
#[derive(Debug, Args)]
#[usage(
    example = "phux service install",
    example = "phux service status",
    example = "phux service logs -f",
    after_help = "See also: `phux server` runs a server in the foreground."
)]
pub(crate) struct ServiceArgs {
    #[usage(subcommand)]
    pub(crate) action: ServiceAction,
}

/// `phux service <action>` — manage the per-user service unit.
#[derive(Debug, Subcommands)]
pub(crate) enum ServiceAction {
    /// Write the unit and hand it to the init system
    ///
    /// Idempotent: rerunning reconciles an existing unit, so changing a
    /// listener address is `install` again with the new flag.
    Install {
        /// Accept QUIC clients on this `HOST:PORT`. A routable address
        /// requires a `phux pair` token. Needs `[policy] mode = "paired"`:
        /// with no mode set, install writes it; `local` is refused.
        #[usage(long, value_name = "HOST:PORT")]
        quic: Option<std::net::SocketAddr>,

        /// Accept WebSocket clients on this `HOST:PORT`. The fallback for
        /// networks that block UDP.
        #[usage(long, value_name = "HOST:PORT")]
        listen: Option<String>,

        /// Write a session archive when the service stops. The server keeps
        /// its sessions across a restart either way.
        #[usage(long)]
        restore: bool,

        /// Run the supervised server as a hub. The service loads
        /// enabled `[[satellites]]` entries and keeps their links connected
        /// across login, logout, and reboot.
        #[usage(long)]
        hub: bool,

        /// Never stop a running server to install. When one is live, write
        /// the unit and arm it instead of loading it, so the supervisor
        /// takes over the next time a server starts. Without this, an
        /// install over a live server is refused.
        #[usage(long)]
        adopt: bool,

        /// Print the unit (and the restore wrapper) to stdout without
        /// writing or loading anything.
        #[usage(long, conflicts("--json"))]
        print: bool,

        #[usage(flatten)]
        json: JsonOpt,
    },

    /// Start the server the way it is set up here
    ///
    /// Through its unit, which is left as it is, or by itself where none is
    /// installed. A server that runs goes on.
    Start {
        #[usage(flatten)]
        json: JsonOpt,
    },

    /// Bring an installed unit's restart policy up to date, in place
    ///
    /// Rewrites only the keys that carry the restart policy and leaves the
    /// rest of the unit alone. Nothing is stopped. On macOS the corrected
    /// policy takes effect at the next login or reboot.
    Reconcile {
        /// Print the reconciled unit to stdout without writing anything.
        #[usage(long, conflicts("--json"))]
        print: bool,

        #[usage(flatten)]
        json: JsonOpt,
    },

    /// Unload the unit and remove what `install` wrote
    Uninstall {
        #[usage(flatten)]
        json: JsonOpt,
    },

    /// Report whether a unit is installed and running
    Status {
        #[usage(flatten)]
        json: JsonOpt,
    },

    /// Show the supervised server's log
    Logs {
        /// Follow the log as it grows.
        #[usage(short = 'f', long)]
        follow: bool,

        /// How many trailing lines to show.
        #[usage(short = 'n', long, default = "200", default_value_t = 200)]
        lines: u32,
    },

    /// Delete the accumulated per-pid `client-*.log` files
    #[usage(name = "prune-logs")]
    PruneLogs {
        /// Report how many would be removed, and remove nothing.
        #[usage(long)]
        dry_run: bool,

        #[usage(flatten)]
        json: JsonOpt,
    },
}
