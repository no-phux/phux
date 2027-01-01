//! `phux share`: what is asked of a shared folder, which is a block of the
//! server. [`super::two`] asks it.

use std::path::PathBuf;

use usage::{Args, Subcommands};

use super::duration::{DAY_MS, DurationArg, Secs};
use super::pair::PairHost;

/// Share a folder or one file, and work with the files in it
///
/// A share is a block like any other: whoever may see it may read the files,
/// and whoever may type into it may write them. `phux kill SHARE` ends it
/// and every link to it; the folder on disk stays as it is. SHARE is its name,
/// its number (`@7`) or `COMPUTER/NAME`. Paths are those in the share.
#[derive(Debug, Args)]
#[usage(
    example = "phux share create ~/notes",
    example = "phux share write notes plan.md < plan.md",
    example = "phux share link notes --ttl 1h",
    after_help = "See also: `phux cp` copies one file between computers, and `phux upload` and `phux download` move one to or from a server."
)]
pub(crate) struct ShareArgs {
    /// The share verb.
    #[usage(subcommand)]
    pub(crate) action: ShareAction,
    /// Print JSON instead of text (`phux help json`).
    #[usage(long, global)]
    pub(crate) json: bool,
}

/// The file has to be as it was read, or nothing is done.
#[derive(Debug, Args)]
pub(crate) struct BaseFlag {
    /// Only if the file still has this version, as `read --json` and the last
    /// change said it.
    #[usage(long, value_name = "VERSION")]
    pub(crate) base: Option<String>,
}

#[derive(Debug, Subcommands)]
pub(crate) enum ShareAction {
    /// Share a folder, or one file
    ///
    /// A folder that is not there is made. It goes to a session `shares`, so
    /// nobody gets it with a session they may already see. `.git`, `.env`,
    /// `node_modules`, `.venv` and `target` are never shared.
    Create {
        /// The folder or the file. Not `/`, your home itself, or anything in
        /// `.git`.
        path: PathBuf,
        /// What to call it. Without it, the name of the folder or the file.
        #[usage(long)]
        name: Option<String>,
        /// A name to leave out wherever it is in the folder. May be repeated.
        #[usage(long, value_name = "NAME")]
        leave_out: Vec<String>,
        /// Show it beside this block instead. Whoever may see this session can
        /// then read the files.
        #[usage(long)]
        here: bool,
    },
    /// List a folder of a share
    Ls {
        /// The share.
        name: String,
        /// A folder in it.
        path: Option<String>,
    },
    /// Print a file
    ///
    /// All of it, or a part by bytes or by lines. With `--json` a part is at
    /// most 64 KiB unless it is asked for by lines, and says where the next
    /// begins.
    Read {
        /// The share.
        name: String,
        /// The file.
        path: String,
        /// The first byte, from 0.
        #[usage(long, conflicts("--line", "--max-lines"))]
        offset: Option<u64>,
        /// The most bytes.
        #[usage(long, conflicts("--line", "--max-lines"))]
        max_bytes: Option<u64>,
        /// The first line, from 1.
        #[usage(long)]
        line: Option<u64>,
        /// The most lines.
        #[usage(long)]
        max_lines: Option<u64>,
    },
    /// Write a file from stdin or another file
    Write {
        /// The share.
        name: String,
        /// The file. Its folder is made when it is not there.
        path: String,
        /// Read this file instead of stdin.
        #[usage(long, value_name = "FILE")]
        from: Option<PathBuf>,
        /// Write this instead of stdin.
        #[usage(long, conflicts("--from"))]
        text: Option<String>,
        /// Only if there is no such file yet.
        #[usage(long, conflicts("--base"))]
        if_absent: bool,
        #[usage(flatten)]
        base: BaseFlag,
        /// Make it safe to repeat: the same key gets the first answer again.
        #[usage(long)]
        idempotency_key: Option<String>,
    },
    /// Replace text that is in a file once
    Edit {
        /// The share.
        name: String,
        /// The file.
        path: String,
        /// The text.
        #[usage(long)]
        old: String,
        /// What takes its place.
        #[usage(long)]
        new: String,
        #[usage(flatten)]
        base: BaseFlag,
    },
    /// Search the files
    Grep {
        /// The share.
        name: String,
        /// A regular expression.
        pattern: String,
        /// A folder or a file to search in.
        path: Option<String>,
        /// It is plain text.
        #[usage(long)]
        fixed: bool,
        /// Lines to show before and after each match.
        #[usage(long, default = "0")]
        context: u32,
    },
    /// Move a file to a name that is free
    Mv {
        /// The share.
        name: String,
        /// The file.
        from: String,
        /// Its new path.
        to: String,
        #[usage(flatten)]
        base: BaseFlag,
    },
    /// Remove a file
    ///
    /// It stays in `.phux-share/trash` of the folder for 7 days.
    Rm {
        /// The share.
        name: String,
        /// The file.
        path: String,
        #[usage(flatten)]
        base: BaseFlag,
    },
    /// Put back a file that was removed
    Restore {
        /// The share.
        name: String,
        /// The file.
        path: String,
    },
    /// Say what changed, also by other programs
    Changes {
        /// The share.
        name: String,
        /// Only those after this one: `next` of the last answer.
        #[usage(long, default = "0")]
        after: u64,
        /// How long to wait when there is none, at most 1m.
        #[usage(long, default = "0", value_name = "DURATION")]
        wait: DurationArg<Secs, 0, 60_000>,
    },
    /// Print a link that shows a share, another block or a session in a browser
    ///
    /// Whoever has it sees that and nothing else, and can't type or write. It
    /// ends by itself, or with `phux pair revoke ID`. The server has to listen
    /// for browsers (`[policy] mode = "paired"`). The link is a secret.
    Link {
        /// The share, another block, or the name of a session.
        name: String,
        /// How long it lasts, at most 1d.
        #[usage(long, default = "1h", value_name = "DURATION")]
        ttl: DurationArg<Secs, 1_000, DAY_MS>,
        /// The `HOST:PORT` or `wss://` address that browsers reach, instead of
        /// the server's own.
        #[usage(long, value_name = "HOST:PORT")]
        host: Option<PairHost>,
    },
}

impl ShareAction {
    /// The share that is asked. A new one has none, and a link is made only on
    /// the computer that it leads to.
    pub(crate) const fn share(&mut self) -> Option<&mut String> {
        match self {
            Self::Create { .. } | Self::Link { .. } => None,
            Self::Ls { name, .. }
            | Self::Read { name, .. }
            | Self::Write { name, .. }
            | Self::Edit { name, .. }
            | Self::Grep { name, .. }
            | Self::Mv { name, .. }
            | Self::Rm { name, .. }
            | Self::Restore { name, .. }
            | Self::Changes { name, .. } => Some(name),
        }
    }

    /// Whether every file stays as it is.
    pub(crate) const fn only_reads(&self) -> bool {
        matches!(
            self,
            Self::Ls { .. } | Self::Read { .. } | Self::Grep { .. } | Self::Changes { .. }
        )
    }
}
