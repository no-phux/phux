//! `phux share`: the folders this server serves, and folder-scoped grants.
//!
//! `create`, `ls`, `read`, `write`, `edit`, `mv`, `rm`, `restore`, `grep`, and
//! `changes` talk to the server. `grant`, `grants`, and `revoke` write the
//! workload registry on this machine. Shares are on unless `[share] enabled`
//! is false.

use std::path::PathBuf;
use std::process::ExitCode;

use phux_protocol::share::{ShareAccess, SharePath, ShareScope};
use usage::{Args, Subcommands, ValueEnum};

use super::json_err::CliError;
use super::workload::Report;

mod grant;
mod link;
mod store;

/// A share grant's lifetime: from 1 second through 12 hours.
pub(crate) type ShareTtl =
    super::duration::DurationArg<super::duration::Secs, 1_000, { 12 * super::duration::HOUR_MS }>;

/// `ro` or `rw` on `phux share grant --access`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum ShareAccessFlag {
    /// Read the prefix.
    Ro,
    /// Read and write the prefix.
    Rw,
}

impl From<ShareAccessFlag> for ShareAccess {
    fn from(access: ShareAccessFlag) -> Self {
        match access {
            ShareAccessFlag::Ro => Self::Read,
            ShareAccessFlag::Rw => Self::ReadWrite,
        }
    }
}

/// Read and write a share, or mint and revoke a grant
///
/// `create`, `ls`, `read`, `write`, `edit`, `mv`, `rm`, `restore`, `grep`, and
/// `changes` use the server. Shares are on unless `[share] enabled` is
/// false. `grant`, `grants`, and `revoke` write
/// the workload registry on this machine and never a terminal scope.
#[derive(Debug, Args)]
#[usage(
    example = "phux share create --path /srv/docs docs",
    example = "phux share ls docs",
    example = "phux share read docs notes.md",
    after_help = "See also: `phux cp` copies one file between machines, and `phux upload` and `phux download` move one file to or from a server."
)]
pub(crate) struct ShareArgs {
    /// The share verb.
    #[usage(subcommand)]
    pub(crate) action: ShareAction,
    /// Print JSON instead of text (`phux help json`).
    #[usage(long, global)]
    pub(crate) json: bool,
}

#[derive(Debug, Subcommands)]
pub(crate) enum ShareAction {
    /// Make a share directory and print the config lines for it
    Create {
        /// Share name.
        name: String,
        /// Directory. `~` is your home. Not `/`, your home itself, or a
        /// path inside `.git`.
        #[usage(long)]
        path: String,
    },
    /// List one directory in a share
    Ls {
        /// Share name.
        name: String,
        /// Directory inside the share. Omit to list the top.
        #[usage(long)]
        prefix: Option<String>,
    },
    /// Print one file
    Read {
        /// Share name.
        name: String,
        /// Path inside the share.
        path: String,
    },
    /// Replace one file from a path or from stdin
    Write {
        /// Share name.
        name: String,
        /// Path inside the share.
        path: String,
        /// Read these bytes instead of stdin.
        #[usage(long)]
        from: Option<PathBuf>,
        /// Refuse when the file already exists.
        #[usage(long)]
        if_absent: bool,
        /// Return the first answer again when this write is repeated.
        ///
        /// The key is sent on the publishing request. The same key with a
        /// different request is refused.
        #[usage(long)]
        idempotency_key: Option<String>,
        /// Publish only when the file's revision is this. A missing file
        /// is revision 0.
        #[usage(long)]
        base_rev: Option<u64>,
    },
    /// Replace the one occurrence of `--old` with `--new`
    Edit {
        /// Share name.
        name: String,
        /// Path inside the share.
        path: String,
        /// Text that must occur once in the file.
        #[usage(long)]
        old: String,
        /// Text that replaces that occurrence.
        #[usage(long)]
        new: String,
        /// Edit only when the file's revision is this.
        #[usage(long)]
        base_rev: Option<u64>,
    },
    /// Move one file, replacing the destination only when `--to-rev` matches
    Mv {
        /// Share name.
        name: String,
        /// Path to move.
        from: String,
        /// Path to move it to.
        to: String,
        /// Move only when the source revision is this.
        #[usage(long)]
        from_rev: Option<u64>,
        /// Move only when the destination revision is this. A missing
        /// destination is revision 0. Omitted, the destination must be absent.
        #[usage(long)]
        to_rev: Option<u64>,
    },
    /// Release one held share removal
    Confirm {
        /// Approval id from the hold.
        id: String,
    },
    /// Remove one file
    Rm {
        /// Share name.
        name: String,
        /// Path inside the share.
        path: String,
        /// Remove only when the file's revision is this.
        #[usage(long)]
        base_rev: Option<u64>,
    },
    /// Search files in a share
    Grep {
        /// Share name.
        name: String,
        /// Pattern. A regex unless `--fixed`.
        pattern: String,
        /// Directory or file inside the share. Omit to search the top.
        #[usage(long)]
        prefix: Option<String>,
        /// Match the pattern as text, not as a regex.
        #[usage(long)]
        fixed: bool,
        /// Lines to keep before and after a match.
        #[usage(long, default = "0")]
        context: u32,
        /// Most matching lines to return. The server also stops at 10000
        /// and at 1 MiB of match text.
        #[usage(long)]
        max_matches: Option<u32>,
        /// Search files larger than 8 MiB.
        #[usage(long)]
        all: bool,
    },
    /// Put back the newest unexpired trash copy of one file
    Restore {
        /// Share name.
        name: String,
        /// Path inside the share.
        path: String,
    },
    /// Follow changes after a sequence number
    Changes {
        /// Share name.
        name: String,
        /// Return rows with a sequence greater than this.
        #[usage(long, default = "0", default_value_t = 0)]
        after: u64,
        /// How long to wait for a row, at most 1m. A bare number is
        /// seconds. Zero returns what is already there.
        #[usage(long, default = "0", value_name = "DURATION")]
        wait: super::duration::DurationArg<super::duration::Secs, 0, 60_000>,
        /// Most rows to return. At most 1000.
        #[usage(long, default = "100", default_value_t = 100)]
        limit: u32,
    },
    /// Mint a folder-scoped share grant
    ///
    /// NAME is the share folder (1 to 64 of a-z, 0-9, and '-'). An optional
    /// /prefix is a relative path inside it. The grant is a share credential,
    /// not a terminal scope and not a linked machine. It expires: the default is
    /// 1h and the longest is 12h. `--no-expiry` is refused. Without
    /// `--ticket`, a certificate or CSR is read the same way as `phux
    /// workload add-key`. `--ticket` prints a single-use enrollment secret
    /// instead of reading a key.
    Grant {
        /// `NAME` or `NAME/prefix`.
        #[usage(value_name = "NAME[/PREFIX]")]
        target: String,
        /// `ro` or `rw`.
        #[usage(long, value_enum)]
        access: ShareAccessFlag,
        /// Lifetime, at most 12h. A bare number is seconds.
        #[usage(long, default = "1h", value_name = "DURATION")]
        ttl: ShareTtl,
        /// Refused. A share grant always expires.
        #[usage(long)]
        no_expiry: bool,
        /// Print a single-use enrollment ticket instead of reading a key.
        #[usage(long, conflicts("--file", "--cert-out", "--cert-stdout"))]
        ticket: bool,
        /// Read the certificate or CSR from this file instead of stdin.
        #[usage(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// New file to write the certificate issued for a CSR to.
        #[usage(long, value_name = "PATH", conflicts("--cert-stdout"))]
        cert_out: Option<PathBuf>,
        /// Print the certificate chain issued for a CSR on stdout.
        #[usage(long)]
        cert_stdout: bool,
    },
    /// List share grants
    Grants,
    /// Copy files from a share onto this machine
    ///
    /// Every name is checked with [`SharePath::parse`](phux_protocol::share::SharePath::parse)
    /// before it is placed under DEST. The folder store is not in this build,
    /// so an authorized copy returns `not_yet_available` (S04).
    Pull {
        /// `NAME` or `NAME/prefix`.
        #[usage(value_name = "NAME[/PREFIX]")]
        target: String,
        /// Directory to write into.
        dest: PathBuf,
    },
    /// Copy files from this machine onto a share
    ///
    /// A stale revision writes a conflict copy beside the file. The folder
    /// store is not in this build, so the transfer returns `not_yet_available`
    /// (S04) and does not pretend the push landed.
    Push {
        /// Local file or directory.
        source: PathBuf,
        /// `NAME` or `NAME/prefix`.
        #[usage(value_name = "NAME[/PREFIX]")]
        target: String,
    },
    /// Revoke a share grant
    ///
    /// Refuses a terminal or linked-machine credential; those stay on
    /// `phux workload revoke`. A `t-...` id withdraws an unspent share ticket.
    Revoke {
        /// `sha256:...` from `phux share grants`, or an unspent share ticket.
        #[usage(value_name = "CREDENTIAL_ID")]
        credential_id: String,
    },
    /// Print a read-only browser link to one session
    ///
    /// Anyone with the link watches SESSION live in a browser and cannot
    /// type, resize, or reach another session. It ends at `--ttl` or on
    /// `phux pair revoke ID`; `phux pair ls` lists it. Needs a WebSocket
    /// listener (`[policy] mode = "paired"`). The link is a secret.
    Link {
        /// Session name.
        session: String,
        /// Lifetime, at most 1d. A bare number is seconds.
        #[usage(long, default = "1h", value_name = "DURATION")]
        ttl: link::LinkTtl,
        /// The `HOST:PORT` or `wss://` URL browsers dial, instead of the
        /// listener's own address.
        #[usage(long, value_name = "HOST:PORT")]
        host: Option<crate::commands::pair::PairHost>,
    },
}

fn publish(
    socket: Option<&PathBuf>,
    json: bool,
    name: &str,
    path: &str,
    opts: &store::WriteOpts<'_>,
) -> ExitCode {
    store::write(socket, json, name, path, opts)
}

fn grep(
    socket: Option<PathBuf>,
    json: bool,
    name: &str,
    request: phux_protocol::share::ShareRequest,
) -> ExitCode {
    store::exchange(socket, json, name, request)
}

#[allow(clippy::too_many_lines, reason = "one arm for each share verb")]
fn change(action: ShareAction, socket: Option<PathBuf>, json: bool) -> ExitCode {
    match action {
        ShareAction::Write {
            name,
            path,
            from,
            if_absent,
            idempotency_key,
            base_rev,
        } => publish(
            socket.as_ref(),
            json,
            &name,
            &path,
            &store::WriteOpts {
                from: from.as_deref(),
                if_absent,
                key: idempotency_key.as_deref(),
                base_rev,
            },
        ),
        ShareAction::Edit {
            name,
            path,
            old,
            new,
            base_rev,
        } => store::exchange(
            socket,
            json,
            &name,
            phux_protocol::share::ShareRequest::Edit {
                path,
                old: old.into_bytes(),
                new: new.into_bytes(),
                base_rev,
            },
        ),
        ShareAction::Mv {
            name,
            from,
            to,
            from_rev,
            to_rev,
        } => store::exchange(
            socket,
            json,
            &name,
            phux_protocol::share::ShareRequest::Mv {
                from,
                to,
                from_rev,
                to_rev,
            },
        ),
        ShareAction::Rm {
            name,
            path,
            base_rev,
        } => store::exchange(
            socket,
            json,
            &name,
            phux_protocol::share::ShareRequest::Rm { path, base_rev },
        ),
        ShareAction::Grep {
            name,
            pattern,
            prefix,
            fixed,
            context,
            max_matches,
            all,
        } => grep(
            socket,
            json,
            &name,
            phux_protocol::share::ShareRequest::Grep {
                prefix: prefix.unwrap_or_default(),
                pattern,
                fixed,
                context,
                max_matches: max_matches.unwrap_or(0),
                all,
            },
        ),
        ShareAction::Restore { name, path } => store::exchange(
            socket,
            json,
            &name,
            phux_protocol::share::ShareRequest::Restore { path },
        ),
        ShareAction::Confirm { id } => crate::commands::approvals::confirm_share(&id, json, socket),
        ShareAction::Create { .. }
        | ShareAction::Ls { .. }
        | ShareAction::Read { .. }
        | ShareAction::Changes { .. }
        | ShareAction::Pull { .. }
        | ShareAction::Push { .. }
        | ShareAction::Grant { .. }
        | ShareAction::Grants
        | ShareAction::Link { .. }
        | ShareAction::Revoke { .. } => ExitCode::SUCCESS,
    }
}

impl ShareArgs {
    /// Files of a share and links are the server's. The rest is kept here or goes to
    /// another computer.
    pub(crate) const fn socketless_verb(&self) -> Option<&'static str> {
        match self.action {
            ShareAction::Create { .. }
            | ShareAction::Pull { .. }
            | ShareAction::Push { .. }
            | ShareAction::Grant { .. }
            | ShareAction::Grants
            | ShareAction::Revoke { .. } => Some("share"),
            _ => None,
        }
    }
}

/// Run `phux share`.
pub(crate) fn run(args: ShareArgs, socket: Option<PathBuf>) -> ExitCode {
    if !matches!(
        args.action,
        ShareAction::Grants | ShareAction::Revoke { .. }
    ) && let Err(reason) = phux_config::machine_policy::MachinePolicy::read().share()
    {
        use crate::commands::json_err::{CliError, codes};
        return grant::finish(
            Err(CliError::new(
                codes::PERMISSION_DENIED,
                reason.to_string(),
                phux_config::machine_policy::REMEDY,
            )),
            args.json,
        );
    }
    let action = match grant::try_run(args.action, args.json) {
        Ok(code) => return code,
        Err(action) => action,
    };
    match action {
        ShareAction::Pull { target, dest } => {
            grant::finish(remote_copy(&target, &dest, false), args.json)
        }
        ShareAction::Push { source, target } => {
            grant::finish(remote_copy(&target, &source, true), args.json)
        }
        ShareAction::Create { name, path } => store::create(&name, &path),
        ShareAction::Ls { name, prefix } => store::exchange(
            socket,
            args.json,
            &name,
            phux_protocol::share::ShareRequest::Ls {
                prefix: prefix.unwrap_or_default(),
            },
        ),
        ShareAction::Read { name, path } => store::read(socket, args.json, &name, &path),
        ShareAction::Restore { name, path } => store::exchange(
            socket,
            args.json,
            &name,
            phux_protocol::share::ShareRequest::Restore { path },
        ),
        ShareAction::Confirm { id } => {
            crate::commands::approvals::confirm_share(&id, args.json, socket)
        }
        ShareAction::Changes {
            name,
            after,
            wait,
            limit,
        } => store::exchange(
            socket,
            args.json,
            &name,
            phux_protocol::share::ShareRequest::Changes {
                after,
                wait_secs: wait.secs_ceil(),
                limit,
            },
        ),
        ShareAction::Link { session, ttl, host } => {
            grant::finish(link::run(&session, ttl, host.as_ref(), socket), args.json)
        }
        ShareAction::Grant { .. } | ShareAction::Grants | ShareAction::Revoke { .. } => {
            ExitCode::SUCCESS
        }
        other => change(other, socket, args.json),
    }
}

fn remote_copy(target: &str, _local: &std::path::Path, push: bool) -> Result<Report, CliError> {
    let scope = ShareScope::from_target(ShareAccess::Read, target).map_err(grant::grammar_error)?;
    if !scope.prefix.as_str().is_empty() {
        SharePath::parse(scope.prefix.as_str()).map_err(grant::grammar_error)?;
    }
    super::share_remote::send(&scope, push)
}
