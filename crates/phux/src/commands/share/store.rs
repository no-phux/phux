//! Read, write, list, and remove files in a configured share.

use std::future::Future;
use std::path::PathBuf;
use std::process::ExitCode;

use phux_client::attach::connection::Connection;
use phux_protocol::caps::ServerFeatureExt2;
use phux_protocol::share::{MAX_SHARE_DATA, MAX_SHARE_FILE, ShareAnswer, ShareCode, ShareRequest};

use crate::commands::ctx;

pub(super) fn create(name: &str, path: &str) -> ExitCode {
    if !phux_config::valid_share_name(name) {
        eprintln!(
            "{name} is not a share name",
            name = crate::output::quoted(name)
        );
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
        "[share]\nenabled = true\n\n[[share.entries]]\nname = {}\npath = {}\n# {}",
        toml_basic(name),
        toml_basic(&root.display().to_string()),
        access_line()
    );
    ExitCode::SUCCESS
}

/// Owner, local, then each enabled `[[satellites]]` name.
///
/// The registry is only read. A full join's authority over `SHARE` is not
/// decided here.
pub(super) fn access_line() -> String {
    let loaded = phux_config::loader::load().map(|config| {
        config
            .satellites
            .into_iter()
            .filter(|satellite| satellite.enabled)
            .map(|satellite| satellite.name)
            .collect::<Vec<_>>()
    });
    access_line_from(loaded.map_err(|error| error.to_string()))
}

fn access_line_from(loaded: Result<Vec<String>, String>) -> String {
    match loaded {
        Ok(joined) => format!("access: {}", access_names(&joined)),
        Err(error) => format!("access: configuration could not be loaded: {error}"),
    }
}

fn toml_basic(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            other => out.push(other),
        }
    }
    out.push('"');
    out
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
    let upload_id =
        (bytes.len() > MAX_SHARE_DATA).then(|| uuid::Uuid::new_v4().simple().to_string());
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
                        upload_id: upload_id.clone(),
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

/// One file, read in chunks of at most [`MAX_SHARE_DATA`].
#[derive(Debug)]
struct ReadFile {
    rev: u64,
    sha256: String,
    size: u64,
    data: Vec<u8>,
}

/// Why a chunked read stopped short of a file.
#[derive(Debug)]
enum ReadFail<E> {
    Fetch(E),
    Refused {
        code: ShareCode,
        detail: Option<String>,
    },
    Expired(u64),
    Unexpected,
    /// A chunk ended before `size`. Printing what arrived would hide the rest.
    Short,
    /// A later chunk disagreed with the first, or the bytes do not match its size.
    Changed,
    /// The first chunk's size is above the share cap. It is not buffered.
    TooLarge,
}

pub(super) fn read(socket: Option<PathBuf>, json: bool, name: &str, path: &str) -> ExitCode {
    let name = name.to_owned();
    let path = path.to_owned();
    ctx::run_local(socket, json, |ctx| {
        let endpoint = ctx.socket().to_path_buf();
        ctx.rt.block_on(async {
            let conn = Connection::connect(&endpoint)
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
            let request_id = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(1));
            let conn = std::sync::Arc::new(tokio::sync::Mutex::new(conn));
            let read = read_all(|offset, max| {
                let conn = std::sync::Arc::clone(&conn);
                let request_id = std::sync::Arc::clone(&request_id);
                let name = name.clone();
                let path = path.clone();
                async move {
                    let id = request_id.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let mut conn = conn.lock().await;
                    phux_client::share::share_request(
                        &mut conn,
                        id,
                        &name,
                        ShareRequest::Read { path, offset, max },
                    )
                    .await
                }
            })
            .await;
            match read {
                Ok(file) => Ok(emit_read(file, json)),
                Err(ReadFail::Fetch(err)) => Err(ctx.unreachable(&err, "share")),
                Err(ReadFail::Refused { code, detail }) => Ok(report(
                    &ShareAnswer::Error {
                        code,
                        detail,
                        current_rev: None,
                        current_sha: None,
                    },
                    json,
                )),
                Err(ReadFail::Expired(oldest)) => {
                    Ok(report(&ShareAnswer::CursorExpired { oldest }, json))
                }
                Err(ReadFail::Unexpected) => {
                    eprintln!("the server's share answer was not a read");
                    Ok(ExitCode::from(1))
                }
                Err(ReadFail::Short) => {
                    eprintln!("the read ended before the end of the file");
                    Ok(ExitCode::from(1))
                }
                Err(ReadFail::Changed) => {
                    eprintln!("the file changed while it was being read");
                    Ok(ExitCode::from(1))
                }
                Err(ReadFail::TooLarge) => {
                    eprintln!("the file is over the share limit");
                    Ok(ExitCode::from(1))
                }
            }
        })
    })
}

fn emit_read(file: ReadFile, json: bool) -> ExitCode {
    if json {
        return report(
            &ShareAnswer::Read {
                rev: file.rev,
                sha256: file.sha256,
                size: file.size,
                offset: 0,
                data: file.data,
            },
            true,
        );
    }
    crate::output::bytes(&file.data);
    ExitCode::SUCCESS
}

/// Bytes of one file. `rev`, `size`, and `sha256` come from the first chunk.
struct Pin {
    rev: u64,
    sha256: String,
    size: u64,
}

/// Buffer one file, then return it only when every chunk matches the first.
///
/// A later revision, size, or hash is [`ReadFail::Changed`]. So is a body
/// whose length is not the pinned size. The buffer is capped at that size
/// and at [`MAX_SHARE_FILE`]. Nothing is returned for the caller to print
/// unless the whole pinned file arrived.
async fn read_all<E, F, Fut>(mut fetch: F) -> Result<ReadFile, ReadFail<E>>
where
    F: FnMut(u64, u32) -> Fut,
    Fut: Future<Output = Result<ShareAnswer, E>>,
{
    let max = u32::try_from(MAX_SHARE_DATA).unwrap_or(u32::MAX);
    let mut offset = 0u64;
    let mut data = Vec::new();
    let mut pin: Option<Pin> = None;
    loop {
        if pin.as_ref().is_some_and(|pin| offset >= pin.size) {
            break;
        }
        let answer = fetch(offset, max).await.map_err(ReadFail::Fetch)?;
        let ShareAnswer::Read {
            rev,
            sha256,
            size,
            offset: chunk_offset,
            data: chunk,
        } = answer
        else {
            return Err(match answer {
                ShareAnswer::Error { code, detail, .. } => ReadFail::Refused { code, detail },
                ShareAnswer::CursorExpired { oldest } => ReadFail::Expired(oldest),
                _ => ReadFail::Unexpected,
            });
        };
        if chunk_offset != offset {
            return Err(ReadFail::Changed);
        }
        if let Some(seen) = &pin {
            if rev != seen.rev || size != seen.size || sha256 != seen.sha256 {
                return Err(ReadFail::Changed);
            }
        } else if size > MAX_SHARE_FILE {
            return Err(ReadFail::TooLarge);
        } else {
            data.reserve(usize::try_from(size).unwrap_or(0));
            pin = Some(Pin { rev, sha256, size });
        }
        let pinned = pin.as_ref().map_or(size, |seen| seen.size);
        let chunk_len = u64::try_from(chunk.len()).unwrap_or(u64::MAX);
        if offset.saturating_add(chunk_len) > pinned {
            return Err(ReadFail::Changed);
        }
        if chunk.is_empty() && offset < pinned {
            return Err(ReadFail::Short);
        }
        data.extend_from_slice(&chunk);
        offset = offset.saturating_add(chunk_len);
        if offset < pinned && chunk.len() < MAX_SHARE_DATA {
            return Err(ReadFail::Short);
        }
    }
    let Some(pin) = pin else {
        return Err(ReadFail::Changed);
    };
    if u64::try_from(data.len()).unwrap_or(u64::MAX) != pin.size {
        return Err(ReadFail::Changed);
    }
    Ok(ReadFile {
        rev: pin.rev,
        sha256: pin.sha256,
        size: pin.size,
        data,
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
    let failed = matches!(
        answer,
        ShareAnswer::Error { .. } | ShareAnswer::CursorExpired { .. }
    );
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
            ShareAnswer::Ls {
                entries, baselined, ..
            } => {
                for entry in entries {
                    let mark = if entry.directory { "/" } else { "" };
                    outln!("{}{mark}", entry.name);
                }
                outln!("{}", access_line());
                if !baselined {
                    eprintln!("warning: this share has not finished a scan");
                }
            }
            ShareAnswer::Removed { path, .. } => outln!("removed {path}"),
            ShareAnswer::Restored { path, rev, .. } => outln!("restored {path} at revision {rev}"),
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
            ShareAnswer::Changes { changes, cursor } => {
                for change in changes {
                    outln!("{} {} {}", change.seq, change.op.as_str(), change.path);
                }
                outln!("cursor {cursor}");
            }
            ShareAnswer::CursorExpired { oldest } => {
                eprintln!("cursor expired; the oldest sequence still held is {oldest}");
            }
            ShareAnswer::Error {
                code,
                detail,
                current_rev,
                current_sha,
            } => eprintln!(
                "{}",
                describe_error(
                    *code,
                    detail.as_deref(),
                    *current_rev,
                    current_sha.as_deref()
                )
            ),
        }
    }
    if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn describe_error(
    code: ShareCode,
    detail: Option<&str>,
    rev: Option<u64>,
    sha: Option<&str>,
) -> String {
    let base = error_text(code, rev, sha);
    match detail {
        Some(detail) if !detail.is_empty() => format!("{base}: {detail}"),
        _ => base,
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
#[path = "store_tests.rs"]
mod tests;
