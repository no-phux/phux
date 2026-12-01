//! Read, write, list, and remove files in a configured share.

use std::path::PathBuf;
use std::process::ExitCode;

use phux_client::attach::connection::Connection;
use phux_protocol::caps::ServerFeatureExt2;
use phux_protocol::share::{MAX_SHARE_DATA, ShareAnswer, ShareCode, ShareRequest};

use crate::commands::ctx;

pub(super) fn create(name: &str, path: &str) -> ExitCode {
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
pub(super) fn access_line() -> String {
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

pub(super) fn access_names(joined: &[String]) -> String {
    let mut names = Vec::with_capacity(joined.len() + 2);
    names.push("owner".to_owned());
    names.push("local".to_owned());
    names.extend(joined.iter().cloned());
    names.join(", ")
}

#[derive(Clone, Copy)]
pub(super) struct WriteOpts<'a> {
    pub(super) from: Option<&'a std::path::Path>,
    pub(super) if_absent: bool,
    pub(super) key: Option<&'a str>,
    pub(super) base_rev: Option<u64>,
}

pub(super) fn write(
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
    let socket = socket.cloned();
    let name = name.to_owned();
    let path = path.to_owned();
    ctx::run_local(socket, json, move |ctx| {
        ctx.rt.block_on(async move {
            let mut conn = Connection::connect(ctx.socket())
                .await
                .map_err(|err| ctx.unreachable(&err, "share"))?;
            if !conn
                .server_features_ext2()
                .contains(ServerFeatureExt2::Share)
            {
                return Err(ctx.unreachable(
                    &phux_client::attach::AttachError::Refused(
                        "this server does not answer SHARE; set [share] enabled = true".to_owned(),
                    ),
                    "share",
                ));
            }
            let mut offset = 0u64;
            let mut request_id = 1u32;
            let mut code = ExitCode::SUCCESS;
            while offset < bytes.len() as u64 || bytes.is_empty() && offset == 0 {
                let start = usize::try_from(offset).unwrap_or(0);
                let end = (start + MAX_SHARE_DATA).min(bytes.len());
                let data = bytes.get(start..end).unwrap_or_default().to_vec();
                let end_flag = end == bytes.len();
                let answer = phux_client::share::share_request(
                    &mut conn,
                    request_id,
                    &name,
                    ShareRequest::Write {
                        path: path.clone(),
                        if_absent: if_absent && offset == 0,
                        idempotency_key: key.filter(|_| end_flag).map(str::to_owned),
                        offset,
                        data,
                        end: end_flag,
                        base_rev: base_rev.filter(|_| end_flag),
                    },
                )
                .await
                .map_err(|err| ctx.unreachable(&err, "share"))?;
                request_id = request_id.saturating_add(1);
                code = report(&answer, json);
                if code != ExitCode::SUCCESS || end_flag {
                    break;
                }
                offset = end as u64;
                if bytes.is_empty() {
                    break;
                }
            }
            Ok(code)
        })
    })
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

pub(super) fn exchange(
    socket: Option<PathBuf>,
    json: bool,
    name: &str,
    request: ShareRequest,
) -> ExitCode {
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
                outln!("{}", access_line());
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

#[cfg(test)]
mod tests {
    use super::{WriteOpts, access_names, write};

    #[test]
    fn access_names_the_owner_the_local_socket_and_joined_machines() {
        assert_eq!(access_names(&[]), "owner, local");
        assert_eq!(
            access_names(&["devbox".to_owned(), "build".to_owned()]),
            "owner, local, devbox, build"
        );
    }

    #[test]
    fn a_chunked_write_dials_once() {
        use std::sync::atomic::{AtomicU64, Ordering};
        use std::sync::{Arc, mpsc};

        use phux_protocol::wire::frame::{Command, FrameKind};

        let dir = tempfile::tempdir().unwrap();
        let payload = dir.path().join("payload");
        std::fs::write(
            &payload,
            vec![1_u8; phux_protocol::share::MAX_SHARE_DATA + 1],
        )
        .unwrap();
        let socket = dir.path().join("phux.sock");
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        listener.set_nonblocking(true).unwrap();
        let dials = Arc::new(AtomicU64::new(0));
        let dials_for_server = Arc::clone(&dials);
        let (recorded, seen) = mpsc::channel();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async move {
                let listener = tokio::net::UnixListener::from_std(listener).unwrap();
                loop {
                    let (stream, _) = listener.accept().await.unwrap();
                    dials_for_server.fetch_add(1, Ordering::Relaxed);
                    let recorded = recorded.clone();
                    tokio::spawn(async move {
                        let frames = phux_client::testkit::ScriptedServer::on_stream(
                            stream,
                            phux_client::testkit::ScriptSpec::new(),
                        )
                        .run()
                        .await;
                        let _ = recorded.send(frames);
                    });
                }
            });
        });

        let code = write(
            Some(&socket),
            false,
            "notes",
            "note",
            &WriteOpts {
                from: Some(&payload),
                if_absent: false,
                key: None,
                base_rev: None,
            },
        );

        assert_eq!(code, std::process::ExitCode::SUCCESS);
        let frames = seen
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        let shares = frames
            .iter()
            .filter(|frame| {
                matches!(
                    frame,
                    FrameKind::Command {
                        command: Command::Share { .. },
                        ..
                    }
                )
            })
            .count();
        assert_eq!(shares, 2, "two chunks travel on the one connection");
        assert_eq!(dials.load(Ordering::Relaxed), 1);
        assert!(
            seen.try_recv().is_err(),
            "a second dial would be a second connection"
        );
    }
}
