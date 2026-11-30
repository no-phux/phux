//! `phux share`: folders the server keeps, off until `[share] enabled`.

use std::path::PathBuf;
use std::process::ExitCode;

use phux_protocol::share::{MAX_SHARE_DATA, ShareAnswer, ShareCode, ShareRequest};
use usage::{Args, Subcommands};

use crate::commands::ctx;

/// Read and write a named share on this server.
///
/// Shares are off until `[share] enabled` is true. `create` only makes the
/// directory and prints the config lines; it does not turn the switch on.
#[derive(Debug, Args)]
pub(crate) struct ShareArgs {
    /// The share verb.
    #[usage(subcommand)]
    pub(crate) action: ShareAction,
}

#[derive(Debug, Subcommands)]
pub(crate) enum ShareAction {
    /// Make a share directory and print the config lines for it.
    Create {
        /// Share name.
        name: String,
        /// Directory. `~` is your home. Not `/`, your home itself, or a
        /// path inside `.git`.
        #[usage(long)]
        path: String,
    },
    /// List one directory in a share.
    Ls {
        /// Share name.
        name: String,
        /// Directory inside the share. Empty lists the top.
        #[usage(long, default = "")]
        prefix: String,
        #[usage(flatten)]
        json: super::JsonOpt,
    },
    /// Print one file.
    Read {
        /// Share name.
        name: String,
        /// Path inside the share.
        path: String,
        #[usage(flatten)]
        json: super::JsonOpt,
    },
    /// Replace one file from a path or from stdin.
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
        #[usage(flatten)]
        json: super::JsonOpt,
    },
    /// Replace the one occurrence of `--old` with `--new`.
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
        #[usage(flatten)]
        json: super::JsonOpt,
    },
    /// Move one file. The destination must be absent unless `--to-rev` matches.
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
        #[usage(flatten)]
        json: super::JsonOpt,
    },
    /// Remove one file.
    Rm {
        /// Share name.
        name: String,
        /// Path inside the share.
        path: String,
        /// Remove only when the file's revision is this.
        #[usage(long)]
        base_rev: Option<u64>,
        #[usage(flatten)]
        json: super::JsonOpt,
    },
    /// Search files in a share.
    Grep {
        /// Share name.
        name: String,
        /// Pattern. A regex unless `--fixed`.
        pattern: String,
        /// Directory or file inside the share. Empty searches the top.
        #[usage(long, default = "")]
        prefix: String,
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
        #[usage(flatten)]
        json: super::JsonOpt,
    },
}

/// Run `phux share`.
pub(crate) fn run(args: ShareArgs, socket: Option<PathBuf>) -> ExitCode {
    match args.action {
        ShareAction::Create { name, path } => create(&name, &path),
        ShareAction::Ls { name, prefix, json } => {
            exchange(socket, json.json, &name, ShareRequest::Ls { prefix })
        }
        ShareAction::Read { name, path, json } => read_file(socket, json.json, &name, path),
        ShareAction::Write {
            name,
            path,
            from,
            if_absent,
            idempotency_key,
            base_rev,
            json,
        } => write(
            socket.as_ref(),
            json.json,
            &name,
            &path,
            &WriteOpts {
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
            json,
        } => exchange(
            socket,
            json.json,
            &name,
            ShareRequest::Edit {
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
            json,
        } => exchange(
            socket,
            json.json,
            &name,
            ShareRequest::Mv {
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
            json,
        } => exchange(
            socket,
            json.json,
            &name,
            ShareRequest::Rm { path, base_rev },
        ),
        ShareAction::Grep {
            name,
            pattern,
            prefix,
            fixed,
            context,
            max_matches,
            all,
            json,
        } => exchange(
            socket,
            json.json,
            &name,
            ShareRequest::Grep {
                prefix,
                pattern,
                fixed,
                context,
                max_matches: max_matches.unwrap_or(0),
                all,
            },
        ),
    }
}

fn create(name: &str, path: &str) -> ExitCode {
    if !phux_config::valid_share_name(name) {
        eprintln!("{name:?} is not a share name");
        return ExitCode::from(2);
    }
    let root = match phux_config::resolve_share_root(path) {
        Ok(root) => root,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
    };
    if let Err(error) = std::fs::create_dir_all(&root) {
        eprintln!("could not create {}: {error}", root.display());
        return ExitCode::from(1);
    }
    outln!(
        "[share]\nenabled = false\n\n[[share.entries]]\nname = \"{name}\"\npath = \"{}\"",
        root.display()
    );
    ExitCode::SUCCESS
}

fn read_file(socket: Option<PathBuf>, json: bool, name: &str, path: String) -> ExitCode {
    exchange(
        socket,
        json,
        name,
        ShareRequest::Read {
            path,
            offset: 0,
            max: u32::try_from(MAX_SHARE_DATA).unwrap_or(u32::MAX),
        },
    )
}

#[derive(Clone, Copy)]
struct WriteOpts<'a> {
    from: Option<&'a std::path::Path>,
    if_absent: bool,
    key: Option<&'a str>,
    base_rev: Option<u64>,
}

fn write(
    socket: Option<&PathBuf>,
    json: bool,
    name: &str,
    path: &str,
    opts: &WriteOpts<'_>,
) -> ExitCode {
    let WriteOpts {
        from,
        if_absent,
        key,
        base_rev,
    } = *opts;
    let bytes = match read_input(from) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(1);
        }
    };
    if bytes.len() as u64 > phux_protocol::share::MAX_SHARE_FILE {
        eprintln!("the file is over the share limit");
        return ExitCode::from(1);
    }
    let mut offset = 0u64;
    let mut code = ExitCode::SUCCESS;
    while offset < bytes.len() as u64 || bytes.is_empty() && offset == 0 {
        let start = usize::try_from(offset).unwrap_or(0);
        let end = (start + MAX_SHARE_DATA).min(bytes.len());
        let data = bytes.get(start..end).unwrap_or_default().to_vec();
        let end_flag = end == bytes.len();
        code = exchange(
            socket.cloned(),
            json,
            name,
            ShareRequest::Write {
                path: path.to_owned(),
                if_absent: if_absent && offset == 0,
                idempotency_key: key.filter(|_| end_flag).map(str::to_owned),
                offset,
                data,
                end: end_flag,
                base_rev: base_rev.filter(|_| end_flag),
            },
        );
        if code != ExitCode::SUCCESS || end_flag {
            break;
        }
        offset = end as u64;
        if bytes.is_empty() {
            break;
        }
    }
    code
}

fn read_input(from: Option<&std::path::Path>) -> Result<Vec<u8>, String> {
    if let Some(path) = from {
        return std::fs::read(path)
            .map_err(|error| format!("could not read {}: {error}", path.display()));
    }
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut std::io::stdin(), &mut bytes)
        .map_err(|error| format!("could not read stdin: {error}"))?;
    Ok(bytes)
}

fn exchange(socket: Option<PathBuf>, json: bool, name: &str, request: ShareRequest) -> ExitCode {
    ctx::run_local(socket, json, |ctx| {
        ctx.rt.block_on(async {
            let answer = phux_client::share::share(ctx.socket(), name, request)
                .await
                .map_err(|err| ctx.unreachable(&err, "share"))?;
            Ok(report(&answer, json))
        })
    })
}

fn report(answer: &ShareAnswer, json: bool) -> ExitCode {
    let failed = matches!(answer, ShareAnswer::Error { .. });
    if json {
        if let Ok(text) = serde_json::to_string(answer) {
            outln!("{text}");
        }
    } else {
        match answer {
            ShareAnswer::Read { data, .. } => crate::output::bytes(data),
            ShareAnswer::Write {
                rev, size, staged, ..
            } => {
                if *staged {
                    outln!("staged {size} bytes");
                } else {
                    outln!("wrote {size} bytes at revision {rev}");
                }
            }
            ShareAnswer::Edited { path, rev, .. } => outln!("edited {path} at revision {rev}"),
            ShareAnswer::Ls { entries, .. } => {
                for entry in entries {
                    let mark = if entry.directory { "/" } else { "" };
                    outln!("{}{mark}", entry.name);
                }
            }
            ShareAnswer::Removed { path, .. } => outln!("removed {path}"),
            ShareAnswer::Moved { from, to, rev, .. } => {
                outln!("moved {from} to {to} at revision {rev}");
            }
            ShareAnswer::Grep { matches, truncated } => {
                for hit in matches {
                    outln!("{}:{}:{}", hit.path, hit.line, hit.text);
                }
                if *truncated {
                    eprintln!("grep output truncated");
                }
            }
            ShareAnswer::Error {
                code,
                current_rev,
                current_sha,
            } => eprintln!(
                "{}",
                error_text(*code, *current_rev, current_sha.as_deref())
            ),
        }
    }
    if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn error_text(code: ShareCode, rev: Option<u64>, sha: Option<&str>) -> String {
    match code {
        ShareCode::StaleRevision => match (rev, sha) {
            (Some(rev), Some(sha)) => {
                format!("the revision is stale; current revision {rev} sha256 {sha}")
            }
            _ => "the revision is stale".to_owned(),
        },
        ShareCode::NotFound => "not found".to_owned(),
        ShareCode::InvalidPath => "the path is not inside the share".to_owned(),
        ShareCode::TooLarge => "the file is too large".to_owned(),
        ShareCode::Forbidden => "the write was refused".to_owned(),
        ShareCode::Conflict => "the idempotency key was used for a different request".to_owned(),
        ShareCode::InvalidPattern => "the pattern is not a valid regex".to_owned(),
    }
}
