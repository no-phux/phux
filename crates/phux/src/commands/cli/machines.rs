//! The `Machines` verbs that pair, enroll, and reach other machines.

use crate::commands::{JsonOpt, RemoteOpt};
use usage::Args;

/// Copy one file from one host to another host's upload sandbox.
#[derive(Debug, Args)]
#[usage(
    about = "Copy one file between hosts",
    long_about = "Copy one file between hosts

The file goes from one computer in `phux host ls` to another. SRC is an absolute path on the server you connect to, or `HOST:/absolute/path` on another computer. DEST is `HOST:` with no path: the file lands in that host's upload sandbox and the command prints the path. A live pane on the destination selects the host; `--pane` names one.

The copy resumes after a dropped connection and is published only when the SHA-256 matches. A file over 67108864 bytes is refused. cp never pairs over ssh.",
    example = "phux cp /srv/logs/app.log mini:",
    example = "phux cp --pane @7 edge:/var/log/syslog mini:",
    after_help = "See also: `phux upload` and `phux download` move a file between this machine and a server."
)]
pub(crate) struct CpArgs {
    /// Absolute path on the server, or `HOST:/absolute/path` on another
    /// computer in `phux host ls`.
    pub(crate) src: String,
    /// Destination host, written `HOST:` with no path.
    pub(crate) dst: String,
    /// Pane on the destination host. Without it, any live pane there.
    #[usage(long, value_name = "TARGET", complete = crate::commands::completers::targets)]
    pub(crate) pane: Option<String>,
    /// Overall deadline, from 1s to 1h. A bare number is seconds.
    #[usage(long, default = "60s", value_name = "DURATION")]
    pub(crate) timeout: crate::commands::duration::SecondToHour,
    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
    #[usage(flatten)]
    pub(crate) remote: RemoteOpt,
}

/// Download a file from a server or another computer
#[derive(Debug, Args)]
#[usage(
    long_about = "Download a file from a server or another computer

The file comes from the server you connect to, or from another computer in `phux host ls`, to this client's filesystem. SOURCE is an absolute path on that server or `HOST:/path` on another computer. LOCAL defaults to SOURCE's file name in the current directory; an existing LOCAL is refused unless --force replaces it. The file moves into place only after its SHA-256 verifies. Download never pairs over ssh. Refused exits nonzero.",
    example = "phux download /srv/logs/app.log",
    example = "phux download --force edge:/var/log/syslog ./syslog",
    after_help = "See also: `phux upload` sends a file the other way, and `phux cp` copies one between machines."
)]
pub(crate) struct DownloadArgs {
    /// Absolute path on the server, or `HOST:/path` on another computer in
    /// `phux host ls`.
    pub(crate) source: String,
    /// Destination file or directory on this client's filesystem.
    pub(crate) local: Option<std::path::PathBuf>,
    /// Replace an existing LOCAL.
    #[usage(long)]
    pub(crate) force: bool,
    /// Overall deadline, from 1s to 1h. A bare number is seconds.
    #[usage(long, default = "60s", value_name = "DURATION")]
    pub(crate) timeout: crate::commands::duration::SecondToHour,
    /// Print JSON instead of text (`phux help json`).
    #[usage(long)]
    pub(crate) json: bool,
    #[usage(flatten)]
    pub(crate) remote: RemoteOpt,
}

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
pub(crate) struct PolicyArgs {
    /// Show the effective policy (default).
    #[usage(value_name = "show")]
    pub(crate) action: Option<String>,
    /// Explain each source and decisions for this destination without connecting.
    #[usage(long)]
    pub(crate) explain: bool,
    /// Limit the decision to one transport or share.
    #[usage(long, value_name = "NAME")]
    pub(crate) transport: Option<String>,
    /// Evaluate incoming traffic instead of a dial.
    #[usage(long)]
    pub(crate) listen: bool,
    /// Original destination before DNS resolution.
    #[usage(long, value_name = "NAME")]
    pub(crate) host: Option<String>,
    /// Peer address for CIDR and relay checks.
    #[usage(long, value_name = "IP:PORT")]
    pub(crate) peer: Option<std::net::SocketAddr>,
    #[usage(flatten)]
    pub(crate) json: JsonOpt,
}

/// Forward ports or your ssh-agent to or from the server
#[derive(Debug, Args)]
#[usage(
    subcommand_negates_reqs = true,
    example = "phux forward -L 3000:localhost:8080",
    example = "phux forward @3",
    example = "phux forward ls",
    long_about = "Forward ports or your ssh-agent to or from the server

Listen on this machine and carry each TCP connection to a port on the machine the phux server runs on, like `ssh -L`, through the phux connection you already have.

`-L 3000:localhost:8080` listens on 127.0.0.1:3000 here and reaches localhost:8080 there; `-L 5173` alone is `-L 5173:localhost:5173`. The server dials only its own loopback unless its `[forward] allow` lists the target. A target that is an absolute path is a Unix socket. `@3` forwards the ports pane @3 listens on; `@3:5173` only that one.

`-R 8080:localhost:3000` is the reverse, like `ssh -R`: the server listens on its own loopback and each connection reaches this machine. Port 0 lets the server pick.

`-L`, `@N` and `-R` combine in one run, which lasts until Ctrl-C; listeners come back after a reconnect. `phux forward ls` lists every forward listener on the server and `phux forward close ID` stops one.

`--agent` serves this machine's ssh-agent to the panes on that server, like `ssh -A`, when the server has `[forward] agent = true`; every signature is shown here for a yes or no first."
)]
pub(crate) struct ForwardArgs {
    #[usage(subcommand)]
    pub(crate) action: Option<ForwardAction>,
    /// A pane whose listening ports to forward: `@N`, or `@N:PORT` for one.
    /// `HOST/@N` is one on a computer you added.
    #[usage(value_name = "PANE")]
    pub(crate) pane: Option<String>,
    /// What to forward: `[BIND_ADDR:]LOCAL_PORT:REMOTE_HOST:REMOTE_PORT`,
    /// `[BIND_ADDR:]LOCAL_PORT:/SOCKET` for a Unix socket there, or `PORT`
    /// for `PORT:localhost:PORT`. Repeat for more than one.
    #[usage(short = 'L', value_name = "SPEC")]
    pub(crate) local: Vec<String>,
    /// What to forward back: `[BIND_ADDR:]SERVER_PORT:LOCAL_HOST:LOCAL_PORT`,
    /// `[BIND_ADDR:]SERVER_PORT:/SOCKET`, or `PORT`. Repeat for more than one.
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
        /// Print JSON instead of text (`phux help json`).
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
        /// Print JSON instead of text (`phux help json`).
        #[usage(long)]
        json: bool,
        #[usage(flatten)]
        remote: RemoteOpt,
    },
}
