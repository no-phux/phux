//! `phux share`: the folders this server serves, and folder-scoped grants.
//!
//! `create`, `ls`, `read`, `write`, `rm`, `restore`, and `confirm` talk to
//! the server. `grant`, `grants`, and `revoke` write the workload registry
//! on this machine.
//! Shares are on unless `[share] enabled` is false.

use std::path::PathBuf;
use std::process::ExitCode;

use phux_protocol::share::ShareAccess;
use usage::{Args, Subcommands, ValueEnum};

mod grant;
mod store;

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
/// `create`, `ls`, `read`, `write`, `rm`, `restore`, and `confirm` use the
/// server. Shares are on unless `[share] enabled` is false. `grant`,
/// `grants`, and `revoke` write the workload registry on this machine and
/// never a terminal scope.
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
        /// Directory. `~` is your home. Not `/`, `/home`, `/Users`, your home
        /// or its parents, a system directory, or a path inside `.git`.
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
    /// Remove one file into the share trash
    ///
    /// The bytes stay in `.phux-share/trash` until they expire.
    Rm {
        /// Share name.
        name: String,
        /// Path inside the share.
        path: String,
        #[usage(flatten)]
        json: super::JsonOpt,
    },
    /// Put back the newest trash entry for a path
    Restore {
        /// Share name.
        name: String,
        /// Path inside the share.
        path: String,
        #[usage(flatten)]
        json: super::JsonOpt,
    },
    /// Release one held share removal
    ///
    /// The id is a held-action approval from `phux approvals`.
    Confirm {
        /// Approval id from `phux approvals` (32 lowercase hex digits).
        id: String,
        #[usage(flatten)]
        json: super::JsonOpt,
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
        ShareAction::Restore { name, path, json } => store::exchange(
            socket,
            json.json,
            &name,
            phux_protocol::share::ShareRequest::Restore { path },
        ),
        ShareAction::Confirm { id, json } => {
            crate::commands::approvals::confirm_share(&id, json.json, socket)
        }
        ShareAction::Grant { .. } | ShareAction::Grants { .. } | ShareAction::Revoke { .. } => {
            ExitCode::SUCCESS
        }
    }
}
