//! `phux share`: the folders this server serves, and folder-scoped grants.
//!
//! `create`, `ls`, `read`, `write`, `rm`, and `changes` talk to the server. `grant`,
//! `grants`, and `revoke` write the workload registry on this machine.
//! Shares are on unless `[share] enabled` is false.

use std::path::PathBuf;
use std::process::ExitCode;

use phux_protocol::share::{ShareAccess, ShareGrammarError, ShareScope};
use usage::{Args, Subcommands, ValueEnum};

mod grant;
mod store;

pub(crate) use grant::parse_ttl;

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
/// `create`, `ls`, `read`, `write`, `rm`, and `changes` use the server. Shares are on
/// unless `[share] enabled` is false. `grant`, `grants`, and `revoke` write
/// the workload registry on this machine and never a terminal scope.
#[derive(Debug, Args)]
pub(crate) struct ShareArgs {
    /// The share verb.
    #[usage(subcommand)]
    pub(crate) action: ShareAction,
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
        /// Directory inside the share. Empty lists the top.
        #[usage(long, default = "")]
        prefix: String,
        #[usage(flatten)]
        json: super::JsonOpt,
    },
    /// Print one file
    Read {
        /// Share name.
        name: String,
        /// Path inside the share.
        path: String,
        #[usage(flatten)]
        json: super::JsonOpt,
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
        #[usage(long)]
        idempotency_key: Option<String>,
        #[usage(flatten)]
        json: super::JsonOpt,
    },
    /// Remove one file
    Rm {
        /// Share name.
        name: String,
        /// Path inside the share.
        path: String,
        #[usage(flatten)]
        json: super::JsonOpt,
    },
    /// Follow changes after a sequence number
    Changes {
        /// Share name.
        name: String,
        /// Return rows with a sequence greater than this.
        #[usage(long, default = "0", default_value_t = 0)]
        after: u64,
        /// Seconds to wait for a row. At most 60. Zero returns what is
        /// already there.
        #[usage(long, default = "0", default_value_t = 0)]
        wait: u64,
        /// Most rows to return. At most 1000.
        #[usage(long, default = "100", default_value_t = 100)]
        limit: u32,
        #[usage(flatten)]
        json: super::JsonOpt,
    },
    /// Copy files from a share onto this machine
    ///
    /// Every name is checked before it is placed under DEST. The copy dials
    /// the share channel and does not use the owner socket.
    Pull {
        /// `NAME` or `NAME/prefix`.
        #[usage(value_name = "NAME[/PREFIX]")]
        target: String,
        /// Directory to write into.
        dest: PathBuf,
    },
    /// Copy files from this machine onto a share
    ///
    /// The copy dials the share channel and does not use the owner socket.
    Push {
        /// Local file or directory.
        source: PathBuf,
        /// `NAME` or `NAME/prefix`.
        #[usage(value_name = "NAME[/PREFIX]")]
        target: String,
    },
    /// Mint a folder-scoped share grant
    ///
    /// NAME is the share folder (1 to 64 of a-z, 0-9, and '-'). An optional
    /// /prefix is a relative path inside it. The grant is a share credential,
    /// not a terminal scope and not a satellite. It expires: the default is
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
        /// Lifetime. `Nh`, `Nm`, `Ns`, or a number of seconds. Default 1h,
        /// maximum 12h.
        #[usage(long, default = "1h", value_name = "DURATION")]
        ttl: String,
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
        /// Emit the result as JSON on stdout.
        #[usage(long)]
        json: bool,
    },
    /// List share grants
    Grants {
        /// Emit the result as JSON on stdout.
        #[usage(long)]
        json: bool,
    },
    /// Revoke a share grant
    ///
    /// Refuses a terminal or satellite credential; those stay on `phux
    /// workload revoke`. A `t-...` id withdraws an unspent share ticket.
    Revoke {
        /// `sha256:...` from `phux share grants`, or an unspent share ticket.
        #[usage(value_name = "CREDENTIAL_ID")]
        credential_id: String,
        /// Emit the result as JSON on stdout.
        #[usage(long)]
        json: bool,
    },
}

/// Run `phux share`.
pub(crate) fn run(args: ShareArgs, socket: Option<PathBuf>) -> ExitCode {
    let action = match grant::try_run(args.action) {
        Ok(code) => return code,
        Err(action) => action,
    };
    match action {
        ShareAction::Create { name, path } => store::create(&name, &path),
        ShareAction::Ls { name, prefix, json } => store::exchange(
            socket,
            json.json,
            &name,
            phux_protocol::share::ShareRequest::Ls { prefix },
        ),
        ShareAction::Read { name, path, json } => store::exchange(
            socket,
            json.json,
            &name,
            phux_protocol::share::ShareRequest::Read {
                path,
                offset: 0,
                max: u32::try_from(phux_protocol::share::MAX_SHARE_DATA).unwrap_or(u32::MAX),
            },
        ),
        ShareAction::Write {
            name,
            path,
            from,
            if_absent,
            idempotency_key,
            json,
        } => store::write(
            socket.as_ref(),
            json.json,
            &name,
            &path,
            from.as_deref(),
            if_absent,
            idempotency_key.as_deref(),
        ),
        ShareAction::Rm { name, path, json } => store::exchange(
            socket,
            json.json,
            &name,
            phux_protocol::share::ShareRequest::Rm { path },
        ),
        ShareAction::Changes {
            name,
            after,
            wait,
            limit,
            json,
        } => store::exchange(
            socket,
            json.json,
            &name,
            phux_protocol::share::ShareRequest::Changes {
                after,
                wait_secs: wait,
                limit,
            },
        ),
        ShareAction::Pull { target, dest } => remote_copy(&target, &dest, false),
        ShareAction::Push { source, target } => remote_copy(&target, &source, true),
        ShareAction::Grant { .. } | ShareAction::Grants { .. } | ShareAction::Revoke { .. } => {
            ExitCode::SUCCESS
        }
    }
}

fn remote_copy(target: &str, _local: &PathBuf, push: bool) -> ExitCode {
    let scope = match ShareScope::from_target(ShareAccess::Read, target) {
        Ok(scope) => scope,
        Err(error) => {
            return super::json_err::emit(false, &grammar(error), 1);
        }
    };
    if !scope.prefix.as_str().is_empty()
        && let Err(error) = phux_protocol::share::SharePath::parse(scope.prefix.as_str())
    {
        return super::json_err::emit(false, &grammar(error), 1);
    }
    match super::share_remote::send(&scope, push) {
        Ok(report) => report.print(false),
        Err(error) => super::json_err::emit(false, &error, 1),
    }
}

fn grammar(error: ShareGrammarError) -> super::json_err::CliError {
    super::json_err::CliError::new(
        super::json_err::codes::USAGE_ERROR,
        error.to_string(),
        "pass NAME or NAME/prefix: the name is 1 to 64 of a-z, 0-9, and '-', and the prefix stays inside that folder",
    )
}
