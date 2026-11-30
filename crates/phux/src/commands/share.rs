//! `phux share`: folders the server keeps. On unless `[share] enabled` is
//! false.

use std::path::PathBuf;
use std::process::ExitCode;

use phux_protocol::share::{MAX_SHARE_DATA, ShareAnswer, ShareCode, ShareRequest};
use usage::{Args, Subcommands};

use crate::commands::ctx;

/// Read and write a named share on this server
///
/// Shares are on unless `[share] enabled` is false. `create` makes the
/// directory and prints the config lines. It does not edit the config.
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
        /// Directory. `~` is your home. Not `/`, `/home`, `/Users`, your
        /// home itself, or a path inside `.git`.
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
}

/// Run `phux share`.
pub(crate) fn run(args: ShareArgs, socket: Option<PathBuf>) -> ExitCode {
    match args.action {
        ShareAction::Create { name, path } => create(&name, &path),
        ShareAction::Ls { name, prefix, json } => {
            exchange(socket, json.json, &name, ShareRequest::Ls { prefix })
        }
        ShareAction::Read { name, path, json } => exchange(
            socket,
            json.json,
            &name,
            ShareRequest::Read {
                path,
                offset: 0,
                max: u32::try_from(MAX_SHARE_DATA).unwrap_or(u32::MAX),
            },
        ),
        ShareAction::Write {
            name,
            path,
            from,
            if_absent,
            idempotency_key,
            json,
        } => write(
            socket.as_ref(),
            json.json,
            &name,
            &path,
            from.as_deref(),
            if_absent,
            idempotency_key.as_deref(),
        ),
        ShareAction::Rm { name, path, json } => {
            exchange(socket, json.json, &name, ShareRequest::Rm { path })
        }
        ShareAction::Restore { name, path, json } => {
            exchange(socket, json.json, &name, ShareRequest::Restore { path })
        }
        ShareAction::Confirm { id, json } => {
            crate::commands::approvals::confirm_share(&id, json.json, socket)
        }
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
        "[share]\nenabled = true\n\n[[share.entries]]\nname = \"{name}\"\npath = \"{}\"\n# {}",
        root.display(),
        access_line()
    );
    ExitCode::SUCCESS
}

/// Owner, local, then each enabled `[[satellites]]` name.
///
/// The registry is only read. A full join's authority over `SHARE` is not
/// decided here.
fn access_line() -> String {
    let joined = phux_config::loader::load().map_or_else(
        |_| Vec::new(),
        |config| {
            config
                .satellites
                .into_iter()
                .filter(|satellite| satellite.enabled)
                .map(|satellite| satellite.name)
                .collect()
        },
    );
    format!("access: {}", access_names(&joined))
}

fn access_names(joined: &[String]) -> String {
    let mut names = Vec::with_capacity(joined.len() + 2);
    names.push("owner".to_owned());
    names.push("local".to_owned());
    names.extend(joined.iter().cloned());
    names.join(", ")
}

fn write(
    socket: Option<&PathBuf>,
    json: bool,
    name: &str,
    path: &str,
    from: Option<&std::path::Path>,
    if_absent: bool,
    key: Option<&str>,
) -> ExitCode {
    let bytes = match read_input(from) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(1);
        }
    };
    let limit = phux_protocol::share::MAX_SHARE_FILE;
    if bytes.len() as u64 > limit {
        eprintln!("too_large: file limit is {limit} bytes");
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
                idempotency_key: key.map(str::to_owned),
                offset,
                data,
                end: end_flag,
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
            ShareAnswer::Ls { entries, .. } => {
                for entry in entries {
                    let mark = if entry.directory { "/" } else { "" };
                    outln!("{}{mark}", entry.name);
                }
                outln!("{}", access_line());
            }
            ShareAnswer::Removed { path, .. } => outln!("removed {path}"),
            ShareAnswer::Restored { path, rev, .. } => outln!("restored {path} at revision {rev}"),
            ShareAnswer::Error { code, detail } => match detail {
                Some(detail) => eprintln!("{}: {detail}", code_name(*code)),
                None => eprintln!("{}", code_text(*code)),
            },
        }
    }
    if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

const fn code_name(code: ShareCode) -> &'static str {
    match code {
        ShareCode::StaleRevision => "stale_revision",
        ShareCode::NotFound => "not_found",
        ShareCode::InvalidPath => "invalid_path",
        ShareCode::TooLarge => "too_large",
        ShareCode::Forbidden => "forbidden",
        ShareCode::CursorExpired => "cursor_expired",
    }
}

const fn code_text(code: ShareCode) -> &'static str {
    match code {
        ShareCode::StaleRevision => "the revision is stale",
        ShareCode::NotFound => "not found",
        ShareCode::InvalidPath => "the path is not inside the share",
        ShareCode::TooLarge => "the file is too large",
        ShareCode::Forbidden => "the write was refused",
        ShareCode::CursorExpired => "the cursor expired",
    }
}

#[cfg(test)]
mod tests {
    use super::access_names;

    #[test]
    fn access_names_the_owner_the_local_socket_and_joined_machines() {
        assert_eq!(access_names(&[]), "owner, local");
        assert_eq!(
            access_names(&["devbox".to_owned(), "build".to_owned()]),
            "owner, local, devbox, build"
        );
    }
}
