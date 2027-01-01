//! The verbs that pair computers, and those that manage who is paired.

use crate::commands::{host, pair::PairAction, workload};
use usage::Args;

/// Mint, rotate, revoke, list, or prune remote credentials
///
/// With no subcommand, mint one credential and print its ID, one-time
/// bearer secret, certificate fingerprint, and connect link (with a QR on
/// a terminal). Minting needs a running server with a remote listener
/// that would accept the credential, or `--relay-route`. `ls`, `prune`,
/// `rotate`, and `revoke` edit the store directly, need no server, and
/// take effect without a restart.
#[allow(
    clippy::struct_excessive_bools,
    reason = "one independent CLI flag per bool, as the verb declares them"
)]
#[derive(Debug, Args)]
// Every flag here mints a credential or is a global the actions repeat, so
// one in front of `ls`, `prune`, `rotate` or `revoke` is a mistake.
#[usage(
    args_conflicts_with_subcommands = true,
    example = "phux pair",
    example = "phux pair --reusable --name studio",
    example = "phux pair --only plan --may type --as Ana",
    example = "phux pair --only plan --as Ana --browser",
    example = "phux pair --only @7 --may start --as nightly",
    example = "phux pair ls"
)]
pub(crate) struct PairArgs {
    #[usage(subcommand)]
    pub(crate) action: Option<PairAction>,

    /// Credential store (default: `$PHUX_WS_TOKENS`).
    #[usage(long, global, value_name = "PATH")]
    pub(crate) tokens: Option<std::path::PathBuf>,

    /// Server certificate PEM, used to print the pairing fingerprint.
    /// Defaults to `PHUX_WS_TLS_CERT`.
    #[usage(long, value_name = "PATH")]
    pub(crate) cert: Option<std::path::PathBuf>,

    /// Show the link only as a large terminal QR; the bearer and the link
    /// are not printed. Includes phone enrollment, as `--enroll` does, and
    /// is refused before minting if the phone could not dial or enroll.
    #[usage(long, conflicts("--json", "--no-qr"))]
    pub(crate) qr: bool,

    /// Write the bearer and connect link to a new mode-0600 file at PATH
    /// and do not print them. PATH must not already exist.
    #[usage(long, value_name = "PATH", conflicts("--json"))]
    pub(crate) secret_file: Option<std::path::PathBuf>,

    /// Absolute expiry (`30d`, `24h`, `15m`, `45s`, or seconds), from 1
    /// second through 30 days. Omitted: a printed link is single use and
    /// lapses unused after ten minutes; a plain `--json` mint never expires.
    #[usage(long, value_name = "DURATION")]
    pub(crate) expires: Option<crate::commands::pair::Expiry>,

    /// Mint a credential any device may use until it is revoked, instead
    /// of a single-use link.
    #[usage(long, conflicts("--expires"))]
    pub(crate) reusable: bool,

    /// Do not render the QR a terminal mint prints beneath the connect
    /// link by default. The link is still printed as text.
    #[usage(long)]
    pub(crate) no_qr: bool,

    /// Server address (`host:port` or a `ws://`/`wss://` URL) to embed in
    /// the connect link. Omitted: the address the wss listener is bound to.
    #[usage(long, value_name = "HOST:PORT")]
    pub(crate) host: Option<crate::commands::pair::PairHost>,

    /// Human-readable server name to embed in the connect link, shown by
    /// the device in its server list. Omitted: this machine's name, its
    /// `MagicDNS` short name when the link dials by it, else its host name.
    #[usage(long, value_name = "NAME")]
    pub(crate) name: Option<String>,

    /// Print JSON instead of text (`phux help json`).
    #[usage(long, global)]
    pub(crate) json: bool,

    /// When minting, revoke any live credential whose bearer matches this
    /// hex token first. `phux host add` passes the previously enrolled
    /// token so re-enrollment does not leave abandoned live credentials.
    #[usage(long, value_name = "HEX")]
    pub(crate) replace_token: Option<String>,

    /// Mint for a relay route instead of a listener: the link dials the
    /// `[[connector]]` relay and names ROUTE, as `phux relay pair --route`
    /// enrolled it. Needs a running server but no bound listener.
    #[usage(long, value_name = "ROUTE", conflicts("--host"))]
    pub(crate) relay_route: Option<String>,

    /// The `[[connector]]` relay (its `relay = "HOST:PORT"`) a
    /// `--relay-route` link dials. Needed only when several are
    /// configured.
    #[usage(long, value_name = "HOST:PORT", requires("--relay-route"))]
    pub(crate) relay: Option<String>,

    /// Mint for this server's iroh endpoint instead of a listener: the
    /// device dials it by public key, directly when the network allows,
    /// through n0's relays otherwise. Turns `[iroh]` on and restarts the
    /// server (panes kept) when it is off.
    #[usage(long, conflicts("--relay-route", "--host"))]
    pub(crate) iroh: bool,

    /// Also mint a single-use enrollment ticket (ten minutes) into the
    /// link, so a device without ssh can enroll a workload certificate.
    /// A mint printed on a terminal implies it; `--json` needs it spelled
    /// out.
    #[usage(long)]
    pub(crate) enroll: bool,

    /// Leave the enrollment ticket out of the link, for a device that is
    /// already enrolled.
    #[usage(long, conflicts("--enroll"))]
    pub(crate) no_enroll: bool,

    /// Hold the device's claim until you approve it here: both screens show
    /// a six-digit code, and `phux pair` asks whether they match (or
    /// `phux pair confirm CODE` / `phux pair reject CODE` answers). The
    /// link's bearer works only once approved. Implies `--enroll`.
    #[usage(long, conflicts("--json", "--no-enroll", "--reusable", "--expires"))]
    pub(crate) confirm: bool,

    /// Invite somebody to one block (`@7`, or what it is called) and to
    /// nothing else of this computer. The link works once, and soon expires;
    /// who paired with it stays until `--expires`, a year without it, or
    /// until the block is closed. `phux pair ls` lists them.
    #[usage(
        long,
        value_name = "BLOCK",
        conflicts("--reusable", "--no-enroll", "--confirm", "--replace-token")
    )]
    pub(crate) only: Option<String>,

    /// What they may do there: `look`, or also `type`. `start` is for a
    /// program on another computer: it sees the block and starts again what
    /// is in it now, for 30 days without `--expires`. Nobody who was invited
    /// answers a question that the block asks.
    #[usage(
        long,
        value_enum,
        value_name = "WHAT",
        default = "look",
        requires("--only")
    )]
    pub(crate) may: crate::commands::pair::MayArg,

    /// What others read of who they are. It is shown as `NAME (guest)`.
    #[usage(long = "as", value_name = "NAME", requires("--only"))]
    pub(crate) as_name: Option<String>,

    /// Make a link that they open in a browser, with no phux of their own. It
    /// works once, within ten minutes, and in that one tab they can come back
    /// for a day at most. Into a chat they only write. A link that types into
    /// anything else runs commands as you, so it asks first, and nothing in a
    /// pane can make one.
    #[usage(
        long,
        requires("--only"),
        conflicts(
            "--qr",
            "--secret-file",
            "--relay-route",
            "--iroh",
            "--enroll",
            "--name",
            "--enable"
        )
    )]
    pub(crate) browser: bool,

    /// Don't ask whether a link may type as you (`--browser`).
    #[usage(long, requires("--browser"))]
    pub(crate) yes: bool,

    /// When no remote listener is bound because `[policy] mode` is unset,
    /// write `mode = "paired"` and restart the server (panes kept) without
    /// asking. A mode that is already set is not rewritten.
    #[usage(long)]
    pub(crate) enable: bool,
}

/// Manage the mTLS workload authority
///
/// The workload CA and the registry of client credentials it admits over
/// mutual TLS. These verbs write the state directory directly and never
/// contact a server; a running server applies each change on its next
/// connection.
#[derive(Debug, Args)]
#[usage(
    example = "phux workload list",
    example = "phux workload authority --init",
    example = "phux workload --json list"
)]
pub(crate) struct WorkloadArgs {
    #[usage(subcommand)]
    pub(crate) action: workload::WorkloadAction,

    /// Print JSON instead of text (`phux help json`).
    #[usage(long, global)]
    pub(crate) json: bool,
}

/// Add and manage the machines phux reaches
///
/// `--role remote` (the default) manages the servers `phux attach <name>`
/// dials (`[[remote]]`); `--role satellite` manages the machines a hub
/// links and dials for its users (`[[satellites]]`).
#[derive(Debug, Args)]
#[usage(
    example = "phux host add me@mini",
    example = "phux host ls",
    example = "phux host rm mini"
)]
pub(crate) struct HostArgs {
    #[usage(subcommand)]
    pub(crate) action: host::HostAction,
}
