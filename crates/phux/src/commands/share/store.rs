//! Read, write, list, and remove files in a configured share.

use std::future::Future;
use std::path::PathBuf;
use std::process::ExitCode;

use phux_protocol::share::{MAX_SHARE_DATA, MAX_SHARE_FILE, ShareAnswer, ShareCode, ShareRequest};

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
                idempotency_key: key.filter(|_| end_flag).map(str::to_owned),
                upload_id: upload_id.clone(),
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
                Err(ReadFail::Refused(code)) => Ok(report(
                    &ShareAnswer::Error {
                        code,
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
                ShareAnswer::Error { code, .. } => ReadFail::Refused(code),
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
    use std::cell::Cell;

    use super::{ReadFail, access_names, read_all};
    use phux_protocol::share::{MAX_SHARE_DATA, ShareAnswer};

    fn answer(rev: u64, sha: &str, offset: u64, size: u64, data: Vec<u8>) -> ShareAnswer {
        ShareAnswer::Read {
            rev,
            sha256: sha.to_owned(),
            size,
            offset,
            data,
        }
    }

    fn slice(offset: u64, size: u64, data: Vec<u8>) -> ShareAnswer {
        answer(7, "sha", offset, size, data)
    }

    fn patterned(len: usize) -> Vec<u8> {
        (0..len)
            .map(|index| u8::try_from((index * 17 + 3) % 251).unwrap_or(0))
            .collect()
    }

    fn take(body: &[u8], offset: u64, max: u32) -> Vec<u8> {
        let start = usize::try_from(offset).unwrap_or(usize::MAX);
        let room = usize::try_from(max).unwrap_or(0).min(MAX_SHARE_DATA);
        body.get(start..)
            .map_or_else(Vec::new, |tail| tail.iter().copied().take(room).collect())
    }

    fn drive(
        mut fetch: impl FnMut(u64, u32) -> ShareAnswer,
    ) -> Result<super::ReadFile, ReadFail<()>> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        runtime.block_on(read_all(|offset, max| {
            let answer = fetch(offset, max);
            async move { Ok::<_, ()>(answer) }
        }))
    }

    #[test]
    fn a_read_past_one_chunk_returns_every_byte() {
        let file = patterned(200 * 1024);
        let got = drive(|offset, max| slice(offset, file.len() as u64, take(&file, offset, max)))
            .expect("full file");
        assert_eq!(got.data, file);
        assert_eq!(got.size, file.len() as u64);
        assert_eq!(got.rev, 7);
        assert!(file.len() > MAX_SHARE_DATA);
    }

    #[test]
    fn a_shrink_mid_read_is_an_error_and_returns_no_bytes() {
        let got = drive(|offset, _max| {
            if offset == 0 {
                answer(1, "sha", 0, 200 * 1024, vec![1; MAX_SHARE_DATA])
            } else {
                answer(1, "sha", offset, 32, vec![2; 32])
            }
        });
        assert!(
            matches!(got, Err(ReadFail::Changed)),
            "a shrink must not print a stale prefix: {got:?}"
        );
    }

    #[test]
    fn a_grow_mid_read_is_an_error() {
        let grown = patterned(300 * 1024);
        let got = drive(|offset, max| {
            let size = if offset == 0 {
                200 * 1024
            } else {
                grown.len() as u64
            };
            answer(1, "sha", offset, size, take(&grown, offset, max))
        });
        assert!(matches!(got, Err(ReadFail::Changed)), "{got:?}");
    }

    #[test]
    fn a_revision_change_mid_read_is_an_error() {
        let file = patterned(200 * 1024);
        let got = drive(|offset, max| {
            let rev = if offset == 0 { 1 } else { 2 };
            answer(
                rev,
                "sha",
                offset,
                file.len() as u64,
                take(&file, offset, max),
            )
        });
        assert!(matches!(got, Err(ReadFail::Changed)), "{got:?}");
    }

    #[test]
    fn a_sha256_change_mid_read_is_an_error() {
        let file = patterned(200 * 1024);
        let got = drive(|offset, max| {
            let sha = if offset == 0 { "one" } else { "two" };
            answer(1, sha, offset, file.len() as u64, take(&file, offset, max))
        });
        assert!(matches!(got, Err(ReadFail::Changed)), "{got:?}");
    }

    #[test]
    fn an_empty_file_reads_as_empty_success() {
        let got = drive(|offset, _max| answer(4, "empty", offset, 0, Vec::new())).expect("empty");
        assert!(got.data.is_empty());
        assert_eq!(got.size, 0);
        assert_eq!(got.rev, 4);
        assert_eq!(got.sha256, "empty");
    }

    #[test]
    fn a_file_of_exactly_one_chunk_reads_fully() {
        let file = patterned(MAX_SHARE_DATA);
        let calls = Cell::new(0u32);
        let got = drive(|offset, max| {
            calls.set(calls.get() + 1);
            if offset == 0 {
                answer(3, "sha", 0, file.len() as u64, take(&file, 0, max))
            } else {
                answer(9, "other", offset, file.len() as u64, Vec::new())
            }
        })
        .expect("one chunk");
        assert_eq!(got.data, file);
        assert_eq!(got.size, file.len() as u64);
        assert_eq!(
            calls.get(),
            1,
            "a full chunk that covers size needs no second read"
        );
    }

    #[test]
    fn a_short_chunk_before_the_file_size_is_an_error() {
        let got = drive(|offset, _max| slice(offset, 200 * 1024, vec![1, 2, 3]));
        assert!(matches!(got, Err(ReadFail::Short)), "{got:?}");
    }

    #[test]
    fn an_empty_chunk_before_the_file_size_is_an_error() {
        let got = drive(|offset, _max| slice(offset, 200 * 1024, Vec::new()));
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
