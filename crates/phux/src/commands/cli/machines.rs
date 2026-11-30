//! The `Machines` verbs that pair, enroll, and reach other machines.

use crate::commands::{RemoteOpt, host, pair::PairAction, share::ShareAction, workload};
use usage::Args;

/// Copy one file from one host to another host's upload sandbox.
#[derive(Debug, Args)]
#[usage(
    about = "Copy one file between hosts",
    long_about = "Copy one file from one host on the hub to another.

SRC is an absolute path on the server you connect to (`/etc/hostname`) or `HOST:/absolute/path` on a satellite. DEST is `HOST:` and has no path. The file lands in that host's upload sandbox: the server chooses the directory and the name, and the command prints the path.

A live terminal on the destination host selects the host. `--pane` names one. With no live terminal the command fails with `no live terminal on HOST; open one or pass --pane`.

The copy runs on this client. It reads with GET_FILE and writes with PUT_FILE, one chunk at a time, and resumes from the last acknowledged offset if the connection drops. The file is published only when the source SHA-256 matches the digest the destination verified. A file over the 67108864 byte limit is refused before anything is written.

cp dials configured remote transports headlessly; it never pairs over SSH. `--json` prints `src`, `dst_host`, `dst_path`, `bytes`, and `sha256`."
)]
pub(crate) struct CpArgs {
    /// Absolute path on the server, or `HOST:/absolute/path` on a satellite.
    pub(crate) src: String,
    /// Destination host, written `HOST:` with no path.
    pub(crate) dst: String,
    /// Terminal on the destination host. Without it, any live terminal there.
    #[usage(long, value_name = "TARGET")]
    pub(crate) pane: Option<String>,
    /// Overall deadline in seconds, bounded to 1..=3600.
    #[usage(long, default = "60", value_name = "SECS")]
    pub(crate) timeout: u64,
    /// Print `src`, `dst_host`, `dst_path`, `bytes`, and `sha256` on stdout.
    #[usage(long)]
    pub(crate) json: bool,
    #[usage(flatten)]
    pub(crate) remote: RemoteOpt,
}

/// Download a file from a server or one of its satellites
#[derive(Debug, Args)]
#[usage(
    long_about = "Download a file from the server you connect to, or from one of its satellites, to this client's filesystem.

SOURCE is an absolute path on that server (`/Users/me/deck.pptx`) or `HOST:/path` for a satellite the server federates; any regular file the serving user can read. LOCAL defaults to SOURCE's file name in the current directory, and a directory LOCAL receives the file under its name. An existing LOCAL is refused unless --force replaces it. Bytes land in a fresh sibling `.phux-part` file and move into place only after the whole-file SHA-256 verifies, so a refusal leaves nothing behind.

Download dials configured remote transports headlessly; it never pairs over SSH. The timeout covers resolution and transfer. Completed prints LOCAL; --json prints the receipt for completed or refused outcomes. Refused exits nonzero."
)]
pub(crate) struct DownloadArgs {
    /// Absolute path on the server, or `HOST:/path` on a satellite.
    pub(crate) source: String,
    /// Destination file or directory on this client's filesystem.
    pub(crate) local: Option<std::path::PathBuf>,
    /// Replace an existing LOCAL.
    #[usage(long)]
    pub(crate) force: bool,
    /// Overall deadline in seconds, bounded to 1..=3600.
    #[usage(long, default = "60", value_name = "SECS")]
    pub(crate) timeout: u64,
    /// Print the structured receipt on stdout, including refusals.
    #[usage(long)]
    pub(crate) json: bool,
    #[usage(flatten)]
    pub(crate) remote: RemoteOpt,
}

/// Forward ports or your ssh-agent to or from the server
#[derive(Debug, Args)]
#[usage(
    subcommand_negates_reqs = true,
    long_about = "Listen on this machine and carry each TCP connection to a port on the machine the phux server runs on, like `ssh -L`, through the phux connection you already have.

`-L 3000:localhost:8080` listens on 127.0.0.1:3000 here and reaches localhost:8080 there; a leading BIND_ADDR changes the local address, and `-L 5173` alone is `-L 5173:localhost:5173`. The server dials only its own loopback (`localhost`, `127.0.0.1`, `::1`, and names under `localhost`) unless its `[forward] allow` lists the target. If the phux connection drops, open connections are closed, the listener stays, and new connections are served once it reconnects.

`@3` forwards the ports pane @3 listens on when the run starts, each on the same port here when it is free; `@3:5173` only that one.

A target that is an absolute path is a Unix socket: `-L 8080:/run/app.sock` reaches a socket on the server that its `[forward] allow` lists exactly, and `-R 8080:/tmp/dev.sock` one on this machine.

`-R 8080:localhost:3000` is the reverse, like `ssh -R`: the server listens on its own 127.0.0.1:8080 and each connection there reaches localhost:3000 on this machine. A leading `localhost:` (both loopback families), `127.0.0.1:` or `[::1]:` picks the server's address; it never listens beyond loopback. Port 0 lets the server pick, and the line printed names the port. After a reconnect it listens on the same port again.

`-L`, `@N` and `-R` combine in one run, which lasts until Ctrl-C or until none is left; a `-R` port another program took while the connection was down is dropped with a warning and the rest go on. `phux forward ls` lists every forward listener on the server, from every client, and `phux forward close ID` stops one: a server listener stops accepting and its open connections go on; a listener here stops listening.

`--agent` serves this machine's ssh-agent to the panes on that server instead, like `ssh -A`, when the server has `[forward] agent = true`: `ssh` and `git` in a pane there can list your keys and ask for signatures, and every signature is shown here for a yes or no first. Nothing can add or remove keys. Runs in the foreground until Ctrl-C."
)]
pub(crate) struct ForwardArgs {
    #[usage(subcommand)]
    pub(crate) action: Option<ForwardAction>,
    /// A pane whose listening ports to forward: `@N`, or `@N:PORT` for one.
    #[usage(value_name = "PANE")]
    pub(crate) pane: Option<String>,
    /// What to forward: `[BIND_ADDR:]LOCAL_PORT:REMOTE_HOST:REMOTE_PORT`,
    /// `[BIND_ADDR:]LOCAL_PORT:/SOCKET` for a Unix socket there, or `PORT`
    /// for `PORT:localhost:PORT`. Repeat for more than one.
    #[usage(short = 'L', value_name = "SPEC")]
    pub(crate) local: Vec<String>,
    /// What to forward back: `[BIND_ADDR:]SERVER_PORT:LOCAL_HOST:LOCAL_PORT`,
    /// `[BIND_ADDR:]SERVER_PORT:/SOCKET` for a Unix socket here, or `PORT`
    /// for `PORT:localhost:PORT`, listening on the server's loopback. Repeat
    /// for more than one.
    #[usage(short = 'R', value_name = "SPEC")]
    pub(crate) reverse: Vec<String>,
    /// Serve this machine's ssh-agent (`SSH_AUTH_SOCK`) to the server's
    /// panes, asking here before each signature.
    #[usage(long, conflicts("-L", "-R", "PANE"))]
    pub(crate) agent: bool,
    /// With `--agent`: sign without asking. Any process in any pane on
    /// that server can then use your keys while this runs, the same risk
    /// as `ssh -A`.
    #[usage(long, requires("--agent"))]
    pub(crate) yes: bool,
    #[usage(flatten)]
    pub(crate) remote: RemoteOpt,
}

impl ForwardArgs {
    /// The `--remote` this run dials: `ls` or `close`'s own, else the one
    /// before the verb (`phux forward --remote mini ls`).
    pub(crate) fn verb_remote(&self) -> Option<&str> {
        let own = match &self.action {
            Some(ForwardAction::Ls { remote, .. } | ForwardAction::Close { remote, .. }) => {
                remote.remote.as_deref()
            }
            None => None,
        };
        own.or(self.remote.remote.as_deref())
    }

    /// Whether a flag that starts a forward was given.
    pub(crate) const fn starts_a_forward(&self) -> bool {
        self.pane.is_some()
            || !self.local.is_empty()
            || !self.reverse.is_empty()
            || self.agent
            || self.yes
    }
}

/// The forward listener registry's verbs.
#[derive(Debug, usage::Subcommands)]
pub(crate) enum ForwardAction {
    /// List every forward listener on the server, from every client
    Ls {
        /// Print the listeners as JSON on stdout.
        #[usage(long)]
        json: bool,
        #[usage(flatten)]
        remote: RemoteOpt,
    },
    /// Stop a forward listener, whichever client holds it
    Close {
        /// The listener's ID, as `phux forward ls` prints it.
        #[usage(value_name = "ID")]
        id: u64,
        #[usage(flatten)]
        remote: RemoteOpt,
    },
}

/// Mint, rotate, revoke, list, or prune remote credentials
///
/// With no subcommand, mint one credential into the server's store and
/// print its stable ID, one-time bearer secret, and certificate fingerprint.
/// On a terminal the connect link is followed by a scannable QR of it
/// (`--no-qr` leaves it out). Both forms include phone enrollment when a
/// QR is shown; they refuse before minting if the phone cannot enroll.
/// `--qr` is the camera form: a large terminal QR and a clear expiry line,
/// with the bearer and connect link omitted from the text (they exist only
/// inside the QR). `--secret-file PATH` is the off-camera pre-pair: the
/// bearer is written to a new mode-0600 file and is not printed. `--json`
/// still prints the bearer for `phux host add` and cannot combine with
/// `--qr` or `--secret-file`. `ls` lists ids with mint time, last seen,
/// and revoked status; `prune --unused-for DURATION` revokes idle credentials; `rotate`
/// replaces the bearer with a bounded overlap; `revoke` denies all
/// generations on future connections. These operations update the store
/// directly and take effect without restarting the server.
///
/// Minting first asks the running server (`--socket`) which remote
/// listeners it has bound, and mints nothing when none would accept the
/// credential: no server, no bound listener, `--host` with no wss
/// listener, or `--qr` with no address a device can dial. On a tailnet
/// with `MagicDNS` the link names the host's `MagicDNS` name rather than its
/// tailnet address. `--relay-route`
/// mints for a relay route instead, which needs the server to answer but
/// no bound listener. When nothing is bound because `[policy] mode` is
/// unset, a terminal asks once whether to write `mode = "paired"` and
/// restart the server (panes are kept). `--json`, and a run whose stdin
/// is not a terminal, do not ask. `--enable` answers yes without a
/// prompt. A mode that is already set is left as it is; that refusal names `--listen` or
/// `--quic`. `ls`, `prune`, `rotate`, and `revoke` only edit the store
/// and need no server.
#[allow(
    clippy::struct_excessive_bools,
    reason = "one independent CLI flag per bool, as the verb declares them"
)]
#[derive(Debug, Args)]
pub(crate) struct PairArgs {
    #[usage(subcommand)]
    pub(crate) action: Option<PairAction>,

    /// Versioned credential store to update. Defaults to `PHUX_WS_TOKENS`.
    #[usage(long, global, value_name = "PATH")]
    pub(crate) tokens: Option<std::path::PathBuf>,

    /// Server certificate PEM, used to print the pairing fingerprint.
    /// Defaults to `PHUX_WS_TLS_CERT`.
    #[usage(long, value_name = "PATH")]
    pub(crate) cert: Option<std::path::PathBuf>,

    /// Render the pairing link as a camera-sized terminal QR and do not
    /// print the bearer or the link. The QR is the largest scale that
    /// fits the terminal width. The expiry line says when the credential
    /// stops working, or that it does not expire. Needs a server address:
    /// pass `--host`, or let it derive one from the running server's
    /// bound wss listener. Also includes a single-use phone enrollment
    /// ticket (as `--enroll` does): needs a device-dialable QUIC listener
    /// and a server certificate issued by its workload CA. Refused before
    /// minting if any of these are missing. Cannot combine with `--json`,
    /// which prints the bearer.
    #[usage(long, conflicts("--json", "--no-qr"))]
    pub(crate) qr: bool,

    /// Write the bearer and connect link to PATH (mode 0600, created
    /// anew) and do not print them. PATH must not already exist. This is
    /// the off-camera pre-pair: the filmed terminal never shows the
    /// token. Cannot combine with `--json`, which prints the bearer.
    #[usage(long, value_name = "PATH", conflicts("--json"))]
    pub(crate) secret_file: Option<std::path::PathBuf>,

    /// Absolute expiry for the minted credential (`30d`, `24h`, `15m`,
    /// `45s`, or a bare number of seconds), from 1 second through 30
    /// days; any device may use it until then. Omitted: a printed link
    /// (and a `--json --enroll` mint) is single use: unused after ten
    /// minutes it stops working, and the device that pairs first keeps
    /// it until it is revoked. A plain `--json` mint does not expire. The
    /// human output always states which of those is true. Admission
    /// fails after the instant; revocation still works.
    #[usage(long, value_name = "DURATION")]
    pub(crate) expires: Option<String>,

    /// Mint a credential any device may use until it is revoked, instead
    /// of a single-use link.
    #[usage(long, conflicts("--expires"))]
    pub(crate) reusable: bool,

    /// Do not render the QR a terminal mint prints beneath the connect
    /// link by default. The link is still printed as text.
    #[usage(long)]
    pub(crate) no_qr: bool,

    /// Server address (`host:port`, or a full `ws://`/`wss://` URL) to
    /// embed in the connect link so it is fully self-contained; the
    /// running server must have a wss listener bound behind it. Omitted:
    /// the address its wss listener is bound to (an overlay address for
    /// a `0.0.0.0`/`::` bind); with no such address no link is printed
    /// (the device enters the address itself).
    #[usage(long, value_name = "HOST:PORT")]
    pub(crate) host: Option<String>,

    /// Human-readable server name to embed in the connect link, shown by
    /// the device in its server list. Omitted: this machine's name, its
    /// `MagicDNS` short name when the link dials by it, else its host name.
    #[usage(long, value_name = "NAME")]
    pub(crate) name: Option<String>,

    /// Emit the mint, rotation, revocation, list, or prune result as JSON
    /// on stdout. `phux host add` consumes the mint document over ssh.
    #[usage(long, global)]
    pub(crate) json: bool,

    /// When minting, revoke any live credential whose bearer matches this
    /// hex token first. `phux host add` passes the previously enrolled
    /// token so re-enrollment does not leave abandoned live credentials.
    #[usage(long, value_name = "HEX")]
    pub(crate) replace_token: Option<String>,

    /// Mint for a relay route instead of a listener: the connect link
    /// dials the `[[connector]]` relay this server tunnels to, pins the
    /// relay's certificate, and names ROUTE as its TLS server name (the
    /// route `phux relay pair --route` enrolled). Needs a running server
    /// but no bound listener; the link reaches the server while its
    /// connector holds the route.
    #[usage(long, value_name = "ROUTE", conflicts("--host"))]
    pub(crate) relay_route: Option<String>,

    /// The `[[connector]]` relay (its `relay = "HOST:PORT"`) a
    /// `--relay-route` link dials. Needed only when several are
    /// configured.
    #[usage(long, value_name = "HOST:PORT", requires("--relay-route"))]
    pub(crate) relay: Option<String>,

    /// Also mint a single-use enrollment ticket into the link, so a
    /// device without ssh (a phone) enrolls a workload certificate for a
    /// key it generates and keeps. Needed to reach a server in `paired`
    /// policy mode. Every link a terminal mint prints, QR or not,
    /// implies this, including through a relay; `--json` needs it
    /// spelled out. The ticket expires in ten minutes. With
    /// `--relay-route` the device enrolls end to end through the relay.
    #[usage(long)]
    pub(crate) enroll: bool,

    /// Leave the enrollment ticket out of the link, for a device that is
    /// already enrolled.
    #[usage(long, conflicts("--enroll"))]
    pub(crate) no_enroll: bool,

    /// When no remote listener is bound because `[policy] mode` is unset,
    /// write `mode = "paired"` and restart the server (`phux upgrade`,
    /// panes kept) without asking. On a terminal, `phux pair` asks once
    /// and this flag is the yes. With no terminal, or with `--json`, and
    /// without this flag, pairing refuses in one line that names this flag
    /// and the setting.
    /// A listener that is already bound is left alone, and a mode that is
    /// already set is not rewritten.
    #[usage(long)]
    pub(crate) enable: bool,
}

/// Manage the mTLS workload authority
///
/// The workload CA and the registry of client credentials it admits over
/// mutual TLS. `authority` prints the CA fingerprint (`--init` creates
/// the CA); `add-key` enrolls a client certificate or signs a CSR read
/// from stdin or `--file`, never from the command line; `list` and
/// `revoke` show and retire credentials. `repair-paired` explicitly restores
/// the permissions missing from an old full-control paired device. These write the state directory
/// directly and never contact a server; a running server applies each
/// change on its next connection, with no restart.
#[derive(Debug, Args)]
pub(crate) struct WorkloadArgs {
    #[usage(subcommand)]
    pub(crate) action: workload::WorkloadAction,

    /// Emit the result as JSON on stdout.
    #[usage(long, global)]
    pub(crate) json: bool,
}

/// Mint and revoke folder-scoped share grants
///
/// A share grant names one share folder and, optionally, a prefix inside
/// it. It is not a terminal credential and not a satellite: nothing here
/// can open a terminal or a PTY. Grants expire within 12 hours. These
/// write the workload registry directly and never contact a server.
#[derive(Debug, Args)]
pub(crate) struct ShareArgs {
    #[usage(subcommand)]
    pub(crate) action: ShareAction,

    /// Emit the result as JSON on stdout.
    #[usage(long, global)]
    pub(crate) json: bool,
}

/// Add and manage the machines phux reaches
///
/// One namespace over both machine registries. `--role remote` (the
/// default) manages the servers `phux attach <name>` dials; `--role
/// satellite` manages the peers a federation hub dials for its users.
/// The two registries stay separate in config (`[[remote]]` vs
/// `[[satellites]]`) because they encode opposite trust directions;
/// this verb absorbs the split into a flag.
#[derive(Debug, Args)]
pub(crate) struct HostArgs {
    #[usage(subcommand)]
    pub(crate) action: host::HostAction,
}
