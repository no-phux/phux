//! The `phux host` subcommand and `host add` flag definitions.

use std::path::PathBuf;

use usage::{Args, Subcommands};

use super::super::JsonOpt;
use super::super::enroll::{self};

use super::HostRole;

/// The flags `phux host add` takes, shared with its hidden `enroll`
/// spelling.
#[derive(Debug, Args)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "a usage flag struct; each bool is one independent CLI switch"
)]
pub(crate) struct AddOpts {
    /// Which registry the machine lands in: a server you attach to
    /// (`remote`, the default) or a peer this hub dials for its users.
    #[usage(long, value_enum, default = "remote")]
    pub(crate) role: HostRole,

    /// Local label to register. Defaults to HOST without any `user@`, or
    /// to the host of an endpoint URI.
    #[usage(long, value_name = "NAME")]
    pub(crate) name: Option<String>,

    /// Register this address instead of the routes detected on the host:
    /// `HOST:PORT` (dialed over QUIC) or a full `quic://`/`wss://` URI.
    #[usage(long = "endpoint", value_name = "HOST:PORT")]
    pub(crate) endpoint_override: Option<String>,

    /// QUIC port to configure on the host and dial.
    #[usage(long, value_name = "PORT", default = "8788", default_value_t = enroll::default_quic_port())]
    pub(crate) quic_port: u16,

    /// Start the host's server but skip installing its service unit. The
    /// server will not come back on its own after a reboot.
    #[usage(long)]
    pub(crate) no_service: bool,

    /// Register an `ssh://HOST` entry without contacting the host at all.
    #[usage(long, conflicts("--endpoint", "--no-service"))]
    pub(crate) ssh_only: bool,

    /// The `phux` to run on the host, for when a non-interactive ssh
    /// shell's `PATH` does not find it. Recorded in the entry for later
    /// attaches and renewals.
    #[usage(long, value_name = "PATH", default = "phux")]
    pub(crate) remote_phux: String,

    /// Install phux on the host with the official installer when it is
    /// missing, or update it with its own `phux update` when it is older
    /// than this one. An update keeps the host's panes.
    #[usage(long, conflicts("--ssh-only", "--remote-phux"))]
    pub(crate) install: bool,

    /// Let ssh record the host key of a machine it has never connected to
    /// (`StrictHostKeyChecking=accept-new`); a key that changed is still
    /// refused.
    #[usage(long, conflicts("--ssh-only"))]
    pub(crate) accept_new_host_key: bool,

    /// Manual form only: absolute path to a file holding the pairing token
    /// minted by `phux pair` on the other machine.
    #[usage(long, value_name = "PATH")]
    pub(crate) token_file: Option<PathBuf>,

    /// Manual form only: the other machine's TLS certificate SHA-256
    /// fingerprint, as printed by `phux pair`. Required for `quic://` and
    /// `wss://`.
    #[usage(long, value_name = "FP")]
    pub(crate) cert_fingerprint: Option<String>,

    /// Manual form, `--role remote` only: the TLS server name (SNI) every
    /// dial offers instead of the endpoint's host. Through a relay this is
    /// the route, and `--ca-fingerprint` is required.
    #[usage(long, value_name = "NAME")]
    pub(crate) tls_server_name: Option<String>,

    /// Manual form with `--tls-server-name` on a `quic://` endpoint: the
    /// certificate authority of the server behind the relay route
    /// (`sha256:` and 64 hex digits, as `phux pair --relay-route` prints).
    #[usage(long, value_name = "SHA256")]
    pub(crate) ca_fingerprint: Option<String>,

    /// Pair from a connect link instead of over ssh, registering TARGET as
    /// the name: the `https://phux.sh/connect?...` link `phux pair` prints.
    /// `-` reads the link from stdin, keeping its token out of the process
    /// list.
    #[usage(long, value_name = "LINK")]
    pub(crate) code: Option<String>,

    /// Keep the client certificate's key in this Mac's Secure Enclave
    /// instead of a file. For the ssh form and `--code`; refused, with
    /// nothing changed, on a machine without a Secure Enclave.
    #[usage(long, conflicts("--ssh-only", "--token-file", "--cert-fingerprint"))]
    pub(crate) hardware_key: bool,

    /// Session to attach on arrival (`--role remote` only). Omitted: the
    /// remote server's own last-attach memory decides.
    #[usage(long, value_name = "NAME")]
    pub(crate) session: Option<String>,

    /// Register the entry but leave it disabled (`--role satellite` only).
    #[usage(long)]
    pub(crate) disabled: bool,

    #[usage(flatten)]
    pub(crate) json: JsonOpt,
}

/// `phux host <action>` — CRUD over both machine registries through one
/// namespace.
#[derive(Debug, Subcommands)]
pub(crate) enum HostAction {
    /// Add a machine so `phux attach NAME` reaches it
    ///
    /// `phux host add me@mini` is all a new machine needs: over ssh it
    /// confirms phux is installed there, starts the server and its service,
    /// pairs, and registers the first direct route that answers. Run it
    /// again on a registered machine to check and repair it.
    ///
    /// The manual form registers an endpoint you already hold credentials
    /// for: `phux host add NAME quic://HOST:PORT --token-file PATH
    /// --cert-fingerprint FP` (`wss://` likewise; `ssh://HOST` needs no
    /// credentials). It replaces the whole entry. `phux host add NAME
    /// --code LINK` registers NAME from the connect link `phux pair`
    /// printed, without ssh.
    Add {
        /// `[USER@]HOST[:PORT]` to set up over ssh, an endpoint URI
        /// (`quic://`, `wss://`, `ssh://`) to register as is, a connect link
        /// to register under its own name (or `--name`), or with `--code` the
        /// name to register the link under.
        target: String,

        /// Manual form: the endpoint URI to register, with TARGET as the
        /// entry's name. A connect link here is `--code LINK`.
        endpoint: Option<String>,

        #[usage(flatten)]
        opts: AddOpts,
    },

    /// List registered machines from both registries
    ///
    /// With no `--role`, remotes and linked machines are merged into one
    /// table with a ROLE column; `--role` filters to one registry.
    #[usage(name = "ls", alias = "list")]
    List {
        /// Show only this registry.
        #[usage(long, value_enum)]
        role: Option<HostRole>,

        #[usage(flatten)]
        json: JsonOpt,
    },

    /// List the machines on this computer's Tailscale network
    ///
    /// Reads the local Tailscale client: whether it is connected, every
    /// other machine on the tailnet, which run an OS phux ships for, and
    /// which are already registered. Nothing is registered or contacted.
    /// `--login` first brings the client up, printing a browser sign-in
    /// link when one is needed (`tailscale.auth_url` under `--json`).
    Discover {
        /// Sign in to Tailscale, or reconnect it, before listing.
        #[usage(long)]
        login: bool,

        #[usage(flatten)]
        json: JsonOpt,
    },

    /// Remove a registered machine
    ///
    /// Its token file is left in place. A name registered in both
    /// registries is refused until `--role` disambiguates.
    #[usage(name = "rm", alias = "remove")]
    Remove {
        /// Registered name.
        name: String,

        /// Which registry to remove from. Omitted: both are searched.
        #[usage(long, value_enum)]
        role: Option<HostRole>,

        #[usage(flatten)]
        json: JsonOpt,
    },

    /// Show a registered machine, including its route and credential references
    Show {
        /// Registered name.
        name: String,
        /// Disambiguate a name present in both registries.
        #[usage(long, value_enum)]
        role: Option<HostRole>,
        #[usage(flatten)]
        json: JsonOpt,
    },

    /// Rename a registered machine without changing its route or credentials
    Rename {
        /// Current registered name.
        name: String,
        /// New local label (does not rename the machine over the network).
        new_name: String,
        #[usage(long, value_enum)]
        role: Option<HostRole>,
        #[usage(flatten)]
        json: JsonOpt,
    },

    /// Set the colour a host is drawn in, or go back to its automatic one
    ///
    /// Overrides the palette colour every client hashes a host's name to,
    /// for a `[[remote]]` or `[[satellites]]` entry, or for this machine
    /// with `--local` (`[host] color`). `auto` removes the override. A name
    /// registered in both roles needs `--role`.
    Color {
        /// `NAME COLOR` for a registered host, or `COLOR` alone with
        /// `--local`. COLOR is a palette id (blue, violet, magenta, sky,
        /// coral, olive, slate, copper, green, navy) or `auto`.
        #[usage(required = true, value_name = "[NAME] COLOR", num_args = 1..=2)]
        args: Vec<String>,
        /// Colour this machine instead of a registered host.
        #[usage(long)]
        local: bool,
        /// Disambiguate a name present in both registries.
        #[usage(long, value_enum)]
        role: Option<HostRole>,
        #[usage(flatten)]
        json: JsonOpt,
    },

    /// Renew a remote's workload client certificate over ssh
    ///
    /// Enrolls a fresh certificate the way `phux host add` does, records it
    /// in the entry, and only then revokes the one it replaces on the far
    /// host. Certificates are issued for 90 days; `phux doctor` reports one
    /// within 14 days of expiry.
    Renew {
        /// Registered remote name.
        name: String,

        /// The `phux` to run on the host, for when a non-interactive ssh
        /// shell's `PATH` does not find it. Omitted: the one the entry
        /// recorded when it was added.
        #[usage(long, value_name = "PATH", default = "phux")]
        remote_phux: String,

        /// Make the new key in this Mac's Secure Enclave instead of a file,
        /// and remove the file key it replaces. A host already on a
        /// hardware key stays on one without this flag.
        #[usage(long)]
        hardware_key: bool,

        #[usage(flatten)]
        json: JsonOpt,
    },

    /// Move registered remotes from `wss://` (or ssh) onto QUIC
    ///
    /// For each remote, or just NAME, dials its QUIC route with the saved
    /// token and pin (a kept direct route, else the same host on port
    /// 8788). When it answers, the entry is rewritten to `quic://`;
    /// otherwise it is left as it was. An attach does the same
    /// automatically.
    Upgrade {
        /// Registered remote name. Omitted: every remote.
        name: Option<String>,

        #[usage(flatten)]
        json: JsonOpt,
    },

    /// Attach to a registered remote host (same as `phux attach NAME`)
    Attach {
        /// Registered remote name.
        name: String,
    },

    /// Enable a linked machine (a running local hub dials it now), or resume
    /// a paused remote
    Enable {
        /// Registered host name.
        name: String,
        #[usage(flatten)]
        json: JsonOpt,
    },

    /// Disable a linked machine or pause a remote without forgetting it
    ///
    /// A running hub drops a disabled machine's link; a paused remote stays
    /// registered and nothing dials it.
    Disable {
        /// Registered host name.
        name: String,
        #[usage(flatten)]
        json: JsonOpt,
    },

    /// Mint a one-time code a machine this hub cannot reach joins with
    ///
    /// For a sandbox or VM behind NAT. Registers NAME as an `inbound://`
    /// linked machine and prints a single-use join code; `phux host join CODE`
    /// on that machine enrolls a key and dials out to this hub. The hub
    /// must run `[policy] mode = "paired"`. Revoke an unused code with
    /// `phux workload revoke t-…`, and the joined machine with `phux host
    /// rm NAME`.
    Ticket {
        /// The machine's name: how this hub addresses its panes.
        name: String,

        /// `HOST:PORT` the machine dials. Omitted: this server's live QUIC
        /// listener, as `phux pair` advertises it.
        #[usage(long, value_name = "HOST:PORT")]
        hub: Option<String>,

        /// Minutes the code stays redeemable.
        #[usage(
            long,
            default = "10",
            default_value_t = 10,
            validate = "int(value) >= 1 && int(value) <= 1440",
            validate_error = "must be between 1 and 1440 minutes",
            value_name = "MINUTES"
        )]
        expires_in: i64,

        /// For mail and claims only: register no `inbound://` entry, so this
        /// hub never reaches the machine's panes.
        #[usage(long)]
        mail_only: bool,

        /// For the share channel only: `NAME` is `SHARE` or `SHARE/prefix`,
        /// and the hub enrolls a share credential, never a linked machine's.
        #[usage(long)]
        share_only: bool,

        /// `ro` or `rw` for `--share-only`. Default `rw`.
        #[usage(long, value_name = "ro|rw")]
        access: Option<String>,

        /// Lifetime of a `--share-only` grant: `Nh`, `Nm`, `Ns`, or seconds.
        /// Default 1h, at most 12h. Named machines pass `--no-expiry` instead.
        #[usage(long, value_name = "TTL")]
        ttl: Option<String>,

        /// A named `--share-only` machine lasts until revoked. Refused for
        /// any other ticket.
        #[usage(long)]
        no_expiry: bool,

        #[usage(flatten)]
        json: JsonOpt,
    },

    /// Join a hub as a linked machine with the code `phux host ticket` printed
    ///
    /// Generates a key here, enrolls it with the code's single-use ticket,
    /// records an `[[uplink]]` entry, and asks the running server to dial
    /// the hub and keep that connection up. The hub reaches this machine's
    /// panes through it.
    Join {
        /// The `phux://satellite?...` code from the hub, or `-` to read it
        /// from stdin and keep it out of `ps` and shell history.
        code: String,

        /// For mail and claims only: `phux mail` and `phux claim` here use
        /// the hub's store, and the hub reaches no pane here.
        #[usage(long)]
        mail_only: bool,

        /// For the share channel only: record `link = "share-only"` and do
        /// not dial the hub, so the hub reaches no pane here.
        #[usage(long)]
        share_only: bool,

        #[usage(flatten)]
        json: JsonOpt,
    },

    /// Make Minimal boxes join this hub as linked machines
    ///
    /// A Minimal (minimal.dev) box cannot be dialed, but it reaches this
    /// machine's loopback as `host.min.internal`. `setup` once, then every
    /// box `min session activate` creates shows up here as `min-NAME`, its
    /// panes as `min-NAME/@N`, and leaves when it is destroyed.
    Minimal {
        #[usage(subcommand)]
        action: super::minimal::MinimalAction,
    },
}
