//! Read, write, list, and remove files in a configured share.

use std::future::Future;
use std::path::PathBuf;
use std::process::ExitCode;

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

pub(super) fn write(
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
    if bytes.len() as u64 > phux_protocol::share::MAX_SHARE_FILE {
        eprintln!("the file is over the share limit");
        return ExitCode::from(1);
    }
    let upload_id =
        (bytes.len() > MAX_SHARE_DATA).then(|| uuid::Uuid::new_v4().simple().to_string());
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
                upload_id: upload_id.clone(),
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
    Refused(ShareCode),
    Expired(u64),
    Unexpected,
    /// A chunk ended before `size`. Printing what arrived would hide the rest.
    Short,
}

pub(super) fn read(socket: Option<PathBuf>, json: bool, name: &str, path: &str) -> ExitCode {
    let name = name.to_owned();
    let path = path.to_owned();
    ctx::run_local(socket, json, |ctx| {
        let endpoint = ctx.socket().to_path_buf();
        ctx.rt.block_on(async {
            let read = read_all(|offset, max| {
                let endpoint = endpoint.clone();
                let name = name.clone();
                let path = path.clone();
                async move {
                    phux_client::share::share(
                        &endpoint,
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
                Err(ReadFail::Refused(code)) => Ok(report(&ShareAnswer::Error { code }, json)),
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

/// Read until `offset + len >= size`. A short or empty chunk before `size`
/// is [`ReadFail::Short`], so a truncated file is not printed as complete.
async fn read_all<E, F, Fut>(mut fetch: F) -> Result<ReadFile, ReadFail<E>>
where
    F: FnMut(u64, u32) -> Fut,
    Fut: Future<Output = Result<ShareAnswer, E>>,
{
    let max = u32::try_from(MAX_SHARE_DATA).unwrap_or(u32::MAX);
    let mut offset = 0u64;
    let mut data = Vec::new();
    let mut rev;
    let mut sha256;
    let mut size;
    loop {
        let answer = fetch(offset, max).await.map_err(ReadFail::Fetch)?;
        let ShareAnswer::Read {
            rev: chunk_rev,
            sha256: chunk_sha,
            size: chunk_size,
            offset: chunk_offset,
            data: chunk,
        } = answer
        else {
            return Err(match answer {
                ShareAnswer::Error { code } => ReadFail::Refused(code),
                ShareAnswer::CursorExpired { oldest } => ReadFail::Expired(oldest),
                _ => ReadFail::Unexpected,
            });
        };
        if chunk_offset != offset {
            return Err(ReadFail::Short);
        }
        rev = chunk_rev;
        sha256 = chunk_sha;
        size = chunk_size;
        let next = offset.saturating_add(u64::try_from(chunk.len()).unwrap_or(u64::MAX));
        if chunk.is_empty() {
            if offset >= size {
                break;
            }
            return Err(ReadFail::Short);
        }
        data.extend_from_slice(&chunk);
        if next >= size {
            break;
        }
        if chunk.len() < MAX_SHARE_DATA {
            return Err(ReadFail::Short);
        }
        offset = next;
    }
    Ok(ReadFile {
        rev,
        sha256,
        size,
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
            ShareAnswer::Changes { changes, cursor } => {
                for change in changes {
                    outln!("{} {} {}", change.seq, change.op.as_str(), change.path);
                }
                outln!("cursor {cursor}");
            }
            ShareAnswer::CursorExpired { oldest } => {
                eprintln!("cursor expired; the oldest sequence still held is {oldest}");
            }
            ShareAnswer::Error { code } => eprintln!("{}", code_text(*code)),
        }
    }
    if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

const fn code_text(code: ShareCode) -> &'static str {
    match code {
        ShareCode::StaleRevision => "the revision is stale",
        ShareCode::NotFound => "not found",
        ShareCode::InvalidPath => "the path is not inside the share",
        ShareCode::TooLarge => "the file is too large",
        ShareCode::Forbidden => "the write was refused",
    }
}

#[cfg(test)]
mod tests {
    use super::{ReadFail, access_names, read_all};
    use phux_protocol::share::{MAX_SHARE_DATA, ShareAnswer};

    fn slice(offset: u64, size: u64, data: Vec<u8>) -> ShareAnswer {
        ShareAnswer::Read {
            rev: 7,
            sha256: "sha".to_owned(),
            size,
            offset,
            data,
        }
    }

    #[test]
    fn a_read_past_one_chunk_returns_every_byte() {
        let file: Vec<u8> = (0..200 * 1024)
            .map(|index| u8::try_from((index * 17 + 3) % 251).unwrap_or(0))
            .collect();
        let body = file.clone();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        let got = runtime
            .block_on(read_all(|offset, max| {
                let body = body.clone();
                async move {
                    let start = usize::try_from(offset).unwrap_or(usize::MAX);
                    let room = usize::try_from(max).unwrap_or(0).min(MAX_SHARE_DATA);
                    let data = body
                        .get(start..)
                        .map_or_else(Vec::new, |tail| tail.iter().copied().take(room).collect());
                    Ok::<_, ()>(slice(offset, body.len() as u64, data))
                }
            }))
            .expect("full file");
        assert_eq!(got.data, file);
        assert_eq!(got.size, file.len() as u64);
        assert!(file.len() > MAX_SHARE_DATA);
    }

    #[test]
    fn a_short_chunk_before_the_file_size_is_an_error() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        let got = runtime.block_on(read_all(|offset, _max| async move {
            Ok::<_, ()>(slice(offset, 200 * 1024, vec![1, 2, 3]))
        }));
        assert!(matches!(got, Err(ReadFail::Short)), "{got:?}");
    }

    #[test]
    fn an_empty_chunk_before_the_file_size_is_an_error() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        let got = runtime.block_on(read_all(|offset, _max| async move {
            Ok::<_, ()>(slice(offset, 200 * 1024, Vec::new()))
        }));
        assert!(matches!(got, Err(ReadFail::Short)), "{got:?}");
    }

    #[test]
    fn access_names_the_owner_the_local_socket_and_joined_machines() {
        assert_eq!(access_names(&[]), "owner, local");
        assert_eq!(
            access_names(&["devbox".to_owned(), "build".to_owned()]),
            "owner, local, devbox, build"
        );
    }
}
