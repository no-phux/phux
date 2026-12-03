use std::cell::Cell;

use super::{ReadFail, WriteOpts, access_names, read_all, write};
use phux_protocol::share::{MAX_SHARE_DATA, ShareAnswer, ShareRequest};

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

fn drive(mut fetch: impl FnMut(u64, u32) -> ShareAnswer) -> Result<super::ReadFile, ReadFail<()>> {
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
                        phux_client::testkit::ScriptSpec::new().share_responder(
                            |_name, request| {
                                let end = matches!(request, ShareRequest::Write { end: true, .. });
                                serde_json::to_string(&ShareAnswer::Write {
                                    rev: u64::from(end),
                                    sha256: if end { "aa".to_owned() } else { String::new() },
                                    size: 1,
                                    seq: 1,
                                    staged: !end,
                                })
                                .expect("share answer")
                            },
                        ),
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

#[test]
fn a_refusal_keeps_its_detail() {
    let text = super::describe_error(
        phux_protocol::share::ShareCode::TooLarge,
        Some("file limit is 4 bytes"),
        None,
        None,
    );
    assert!(
        text.contains("file limit is 4 bytes"),
        "the refusal text dropped the detail: {text}"
    );
    let got = drive(|_offset, _max| ShareAnswer::Error {
        code: phux_protocol::share::ShareCode::TooLarge,
        detail: Some("file limit is 4 bytes".to_owned()),
        current_rev: None,
        current_sha: None,
    });
    match got {
        Err(ReadFail::Refused { detail, .. }) => {
            assert_eq!(detail.as_deref(), Some("file limit is 4 bytes"));
        }
        other => panic!("the read dropped the refusal detail: {other:?}"),
    }
}
