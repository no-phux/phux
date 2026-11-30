//! Named folders the server serves (`docs/share.md`).
//!
//! Off unless `[share] enabled` is true. A `SHARE` command then reads,
//! writes, lists, removes, or follows a file in one configured folder. The
//! folder is a directory the server holds open, and `<state>/share/<name>.db`
//! records each file's revision and a change journal.

mod db;
mod journal;
mod scan;
mod store;

use std::path::Path;
use std::time::Duration;

use phux_protocol::share::{MAX_SHARE_WAIT_SECS, ShareAnswer, ShareCode, ShareRequest};
use phux_protocol::wire::frame::{CommandResult, CommandValue, ErrorCode};
use tokio_util::sync::CancellationToken;

use store::ShareStore;

/// Run one `SHARE` command.
///
/// `enabled` false answers [`ErrorCode::Unavailable`] and does not open a
/// folder. Anything else is a JSON [`ShareAnswer`].
#[must_use]
pub fn handle(
    enabled: bool,
    entries: &[phux_config::ShareEntry],
    state_dir: &Path,
    name: &str,
    request: ShareRequest,
    actor: &str,
) -> CommandResult {
    if !enabled {
        return CommandResult::error(
            ErrorCode::Unavailable,
            "share is off: set [share] enabled = true",
        );
    }
    let mut store = match prepare(entries, state_dir, name) {
        Ok(store) => store,
        Err(code) => return json(&ShareAnswer::Error { code }),
    };
    store.set_actor(actor);
    json(&store.perform(request))
}

/// `changes` with a wait. The answer is sent as soon as a row with
/// `seq > after` is durable, or empty when `wait_secs` elapses.
///
/// Dropping this future abandons the wait. The connection task does that
/// when the caller drops the stream, as the satellite mail wait does: the
/// journal is only read, so nothing is taken.
pub async fn watch(
    enabled: bool,
    entries: &[phux_config::ShareEntry],
    state_dir: &Path,
    name: &str,
    request: ShareRequest,
    cancel: &CancellationToken,
) -> CommandResult {
    if !enabled {
        return CommandResult::error(
            ErrorCode::Unavailable,
            "share is off: set [share] enabled = true",
        );
    }
    let ShareRequest::Changes {
        after,
        wait_secs,
        limit,
    } = request
    else {
        return json(&ShareAnswer::Error {
            code: ShareCode::Forbidden,
        });
    };
    let mut store = match prepare(entries, state_dir, name) {
        Ok(store) => store,
        Err(code) => return json(&ShareAnswer::Error { code }),
    };
    let wait = Duration::from_secs(wait_secs.min(MAX_SHARE_WAIT_SECS));
    let deadline = tokio::time::Instant::now() + wait;
    let hub = journal::wake();
    loop {
        if cancel.is_cancelled() {
            return json(&ShareAnswer::Changes {
                changes: Vec::new(),
            });
        }
        let notified = hub.notified();
        tokio::pin!(notified);
        let _ = notified.as_mut().enable();
        let Ok(answer) = store.poll_changes(after, limit) else {
            return json(&ShareAnswer::Error {
                code: ShareCode::Forbidden,
            });
        };
        if !pending(&answer) || wait.is_zero() || tokio::time::Instant::now() >= deadline {
            return json(&answer);
        }
        tokio::select! {
            biased;
            () = cancel.cancelled() => {
                return json(&ShareAnswer::Changes { changes: Vec::new() });
            }
            () = &mut notified => {}
            () = tokio::time::sleep_until(deadline) => {
                return store.poll_changes(after, limit).map_or_else(
                    |_| {
                        json(&ShareAnswer::Error {
                            code: ShareCode::Forbidden,
                        })
                    },
                    |answer| json(&answer),
                );
            }
        }
    }
}

/// Start the external-change scan. It looks every 30 seconds.
pub(crate) fn spawn_scan(state: &crate::state::SharedState, token: &CancellationToken) {
    scan::spawn(state.clone(), token.clone());
}

fn prepare(
    entries: &[phux_config::ShareEntry],
    state_dir: &Path,
    name: &str,
) -> Result<ShareStore, ShareCode> {
    let Some(entry) = entries.iter().find(|entry| entry.name == name) else {
        return Err(ShareCode::NotFound);
    };
    let root = phux_config::resolve_share_root(&entry.path).map_err(|_| ShareCode::InvalidPath)?;
    let database = state_dir.join("share").join(format!("{name}.db"));
    ShareStore::open(&root, &database).map_err(|_| ShareCode::Forbidden)
}

const fn pending(answer: &ShareAnswer) -> bool {
    matches!(answer, ShareAnswer::Changes { changes } if changes.is_empty())
}

fn json(answer: &ShareAnswer) -> CommandResult {
    serde_json::to_string(answer).map_or_else(
        |_| {
            CommandResult::error(
                ErrorCode::InvalidCommand,
                "share answer could not be encoded",
            )
        },
        |text| CommandResult::OkWith(CommandValue::Json(text)),
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use phux_protocol::share::{ShareChangeOp, ShareRequest};
    use phux_protocol::wire::frame::{CommandResult, ErrorCode};

    fn entry(name: &str, path: &std::path::Path) -> phux_config::ShareEntry {
        phux_config::ShareEntry {
            name: name.to_owned(),
            path: path.display().to_string(),
        }
    }

    #[test]
    fn disabled_share_is_unavailable() {
        let result = handle(
            false,
            &[],
            std::path::Path::new("/tmp"),
            "notes",
            ShareRequest::Ls {
                prefix: String::new(),
            },
            "",
        );
        match result {
            CommandResult::Error { code, .. } => assert_eq!(code, ErrorCode::Unavailable),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_write_then_a_staged_chunk_keeps_the_old_bytes() {
        let dir = std::env::temp_dir().join(format!(
            "phux-share-store-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let root = dir.join("notes");
        let state = dir.join("state");
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let entries = [entry("notes", &root)];
        let write = |data: &[u8], end: bool| {
            handle(
                true,
                &entries,
                &state,
                "notes",
                ShareRequest::Write {
                    path: "note".to_owned(),
                    if_absent: false,
                    idempotency_key: None,
                    offset: 0,
                    data: data.to_vec(),
                    end,
                },
                "",
            )
        };
        assert!(matches!(write(b"old", true), CommandResult::OkWith(_)));
        assert_eq!(std::fs::read(root.join("note")).unwrap(), b"old");
        assert!(matches!(write(b"new", false), CommandResult::OkWith(_)));
        assert_eq!(
            std::fs::read(root.join("note")).unwrap(),
            b"old",
            "a chunk that is not the end must not replace the file"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn fixture(
        label: &str,
    ) -> (
        std::path::PathBuf,
        std::path::PathBuf,
        Vec<phux_config::ShareEntry>,
    ) {
        let dir = std::env::temp_dir().join(format!(
            "phux-share-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_nanos())
        ));
        let root = dir.join("notes");
        let state = dir.join("state");
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let entries = vec![entry("notes", &root)];
        (dir, state, entries)
    }

    fn changes_req(after: u64, wait_secs: u64, limit: u32) -> ShareRequest {
        ShareRequest::Changes {
            after,
            wait_secs,
            limit,
        }
    }

    fn write_req(path: &str, data: &[u8]) -> ShareRequest {
        ShareRequest::Write {
            path: path.to_owned(),
            if_absent: false,
            idempotency_key: None,
            offset: 0,
            data: data.to_vec(),
            end: true,
        }
    }

    fn feed(result: CommandResult) -> ShareAnswer {
        match result {
            CommandResult::OkWith(CommandValue::Json(text)) => serde_json::from_str(&text).unwrap(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_publish_a_replacement_and_a_removal_are_ordered() {
        let (dir, state, entries) = fixture("ops");
        assert!(matches!(
            feed(handle(
                true,
                &entries,
                &state,
                "notes",
                write_req("note", b"one"),
                "owner"
            )),
            ShareAnswer::Write { rev: 1, .. }
        ));
        assert!(matches!(
            feed(handle(
                true,
                &entries,
                &state,
                "notes",
                write_req("note", b"two"),
                "owner"
            )),
            ShareAnswer::Write { rev: 2, .. }
        ));
        let removed = feed(handle(
            true,
            &entries,
            &state,
            "notes",
            ShareRequest::Rm {
                path: "note".to_owned(),
            },
            "owner",
        ));
        assert!(matches!(removed, ShareAnswer::Removed { .. }));
        let listed = feed(handle(
            true,
            &entries,
            &state,
            "notes",
            ShareRequest::Changes {
                after: 0,
                wait_secs: 0,
                limit: 10,
            },
            "owner",
        ));
        let ShareAnswer::Changes { changes } = listed else {
            panic!("{listed:?}");
        };
        let ops: Vec<_> = changes.iter().map(|change| change.op).collect();
        assert_eq!(
            ops,
            vec![
                ShareChangeOp::Create,
                ShareChangeOp::Write,
                ShareChangeOp::Rm
            ]
        );
        assert!(changes.iter().all(|change| change.path == "note"));
        assert!(changes.windows(2).all(|pair| pair[0].seq < pair[1].seq));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn changes_for_a_share_the_caller_cannot_name_are_empty() {
        let (dir, state, _) = fixture("denied");
        let missing = feed(handle(
            true,
            &[],
            &state,
            "notes",
            ShareRequest::Changes {
                after: 0,
                wait_secs: 30,
                limit: 100,
            },
            "other-credential",
        ));
        assert_eq!(
            missing,
            ShareAnswer::Error {
                code: ShareCode::NotFound
            }
        );
        let off = watch_sync_unavailable();
        assert!(matches!(
            off,
            CommandResult::Error {
                code: ErrorCode::Unavailable,
                ..
            }
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn watch_sync_unavailable() -> CommandResult {
        handle(
            false,
            &[],
            std::path::Path::new("/tmp"),
            "notes",
            ShareRequest::Changes {
                after: 0,
                wait_secs: 60,
                limit: 1000,
            },
            "other-credential",
        )
    }

    #[tokio::test]
    async fn the_long_poll_wakes_on_a_write_within_100ms() {
        let (dir, state, entries) = fixture("wake");
        let cancel = CancellationToken::new();
        let watching = {
            let state = state.clone();
            let entries = entries.clone();
            let cancel = cancel.clone();
            tokio::spawn(async move {
                watch(
                    true,
                    &entries,
                    &state,
                    "notes",
                    changes_req(0, 30, 10),
                    &cancel,
                )
                .await
            })
        };
        tokio::time::sleep(Duration::from_millis(40)).await;
        let wrote = handle(
            true,
            &entries,
            &state,
            "notes",
            write_req("note", b"hi"),
            "writer",
        );
        assert!(matches!(wrote, CommandResult::OkWith(_)));
        let joined = tokio::time::timeout(Duration::from_millis(100), watching)
            .await
            .expect("the wait noticed the write within 100ms");
        let ShareAnswer::Changes { changes } = feed(joined.expect("watch")) else {
            panic!("changes");
        };
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].path, "note");
        assert_eq!(changes[0].op, ShareChangeOp::Create);
        assert_eq!(changes[0].actor_credential, "writer");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn the_deadline_returns_an_empty_feed() {
        let (dir, state, entries) = fixture("deadline");
        let started = tokio::time::Instant::now();
        let result = watch(
            true,
            &entries,
            &state,
            "notes",
            changes_req(0, 1, 10),
            &CancellationToken::new(),
        )
        .await;
        assert!(started.elapsed() >= Duration::from_millis(800));
        assert!(started.elapsed() < Duration::from_secs(3));
        assert_eq!(
            feed(result),
            ShareAnswer::Changes {
                changes: Vec::new()
            }
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn cancelling_the_caller_abandons_the_wait() {
        let (dir, state, entries) = fixture("abandon");
        let cancel = CancellationToken::new();
        let watching = {
            let state = state.clone();
            let entries = entries.clone();
            let cancel = cancel.clone();
            tokio::spawn(async move {
                watch(
                    true,
                    &entries,
                    &state,
                    "notes",
                    changes_req(0, 60, 10),
                    &cancel,
                )
                .await
            })
        };
        tokio::time::sleep(Duration::from_millis(40)).await;
        let started = std::time::Instant::now();
        cancel.cancel();
        let joined = tokio::time::timeout(Duration::from_millis(200), watching)
            .await
            .expect("the wait ended when the caller dropped it");
        assert!(started.elapsed() < Duration::from_millis(200));
        assert_eq!(
            feed(joined.expect("watch")),
            ShareAnswer::Changes {
                changes: Vec::new()
            }
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ordering_is_monotonic_under_concurrent_writers() {
        let (dir, state, entries) = fixture("order");
        let mut threads = Vec::new();
        for worker in 0..4 {
            let entries = entries.clone();
            let state = state.clone();
            threads.push(std::thread::spawn(move || {
                let mut seqs = Vec::new();
                for n in 0..5 {
                    let answer = feed(handle(
                        true,
                        &entries,
                        &state,
                        "notes",
                        write_req(&format!("w{worker}-{n}"), b"x"),
                        &format!("c{worker}"),
                    ));
                    let ShareAnswer::Write { seq, .. } = answer else {
                        panic!("{answer:?}");
                    };
                    seqs.push(seq);
                }
                seqs
            }));
        }
        let mut all = Vec::new();
        for thread in threads {
            let seqs = thread.join().expect("writer");
            let mut previous = 0;
            for seq in &seqs {
                assert!(*seq > previous, "one writer's sequences go backwards");
                previous = *seq;
            }
            all.extend(seqs);
        }
        all.sort_unstable();
        assert_eq!(all, (1..=20).collect::<Vec<_>>());
        let listed = feed(handle(
            true,
            &entries,
            &state,
            "notes",
            ShareRequest::Changes {
                after: 0,
                wait_secs: 0,
                limit: 100,
            },
            "",
        ));
        let ShareAnswer::Changes { changes } = listed else {
            panic!("{listed:?}");
        };
        let seqs: Vec<_> = changes.iter().map(|change| change.seq).collect();
        assert_eq!(seqs, (1..=20).collect::<Vec<_>>());
        assert!(changes.iter().all(|change| change.path.starts_with('w')));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
