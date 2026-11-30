//! Named folders the server serves (`docs/share.md`).
//!
//! On unless `[share] enabled` is false. A `SHARE` command then reads,
//! writes, lists, or removes a file in one configured folder. The folder
//! is a directory the server holds open, and `<state>/share/<name>.db`
//! records each file's revision.

mod bulk;
mod db;
mod rate;
mod store;
mod trash;

use std::path::Path;

use phux_protocol::share::{ShareAnswer, ShareCode, ShareRequest};
use phux_protocol::wire::frame::{CommandResult, CommandValue, ErrorCode};

use store::ShareStore;

/// Run one `SHARE` command.
///
/// `enabled` false answers [`ErrorCode::Unavailable`] and does not open a
/// folder. Anything else is a JSON [`ShareAnswer`].
#[must_use]
pub fn handle(
    cfg: &phux_config::ShareCfg,
    state_dir: &Path,
    name: &str,
    request: ShareRequest,
    credential: &str,
) -> CommandResult {
    if !cfg.enabled {
        return CommandResult::error(
            ErrorCode::Unavailable,
            "share is off: set [share] enabled = true",
        );
    }
    // No configured folder: expose nothing, and do not create a store.
    if cfg.entries.is_empty() {
        return match request {
            ShareRequest::Ls { prefix } => json(&ShareAnswer::Ls {
                prefix,
                entries: Vec::new(),
            }),
            ShareRequest::Read { .. }
            | ShareRequest::Write { .. }
            | ShareRequest::Rm { .. }
            | ShareRequest::Restore { .. } => json(&ShareAnswer::Error {
                code: ShareCode::NotFound,
                detail: None,
            }),
        };
    }
    let Some(entry) = cfg.entries.iter().find(|entry| entry.name == name) else {
        return json(&ShareAnswer::Error {
            code: ShareCode::NotFound,
            detail: None,
        });
    };
    let Ok(root) = phux_config::resolve_share_root(&entry.path) else {
        return json(&ShareAnswer::Error {
            code: ShareCode::InvalidPath,
            detail: None,
        });
    };
    let database = state_dir.join("share").join(format!("{name}.db"));
    let Ok(store) = ShareStore::open(&root, &database) else {
        return json(&ShareAnswer::Error {
            code: ShareCode::Forbidden,
            detail: None,
        });
    };
    json(&store.perform(request, cfg, credential))
}

/// Whether this share removal is past the bulk-delete rail and must be held.
pub(crate) fn hold_share_rm(
    command: &phux_protocol::wire::frame::Command,
    credential: &str,
    limit: u32,
    window_secs: u64,
) -> bool {
    bulk::hold_share_rm(command, credential, limit, window_secs)
}

/// The credential a share rail counts, or this connection when it has none.
pub(crate) fn credential_key(credential_id: Option<&str>, client: u64) -> String {
    match credential_id {
        Some(id) if !id.is_empty() => id.to_owned(),
        _ => format!("client:{client}"),
    }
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
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod rails_tests;

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use phux_protocol::share::ShareRequest;
    use phux_protocol::wire::frame::{CommandResult, ErrorCode};

    fn entry(name: &str, path: &std::path::Path) -> phux_config::ShareEntry {
        phux_config::ShareEntry {
            name: name.to_owned(),
            path: path.display().to_string(),
        }
    }

    fn cfg(path: &std::path::Path) -> phux_config::ShareCfg {
        phux_config::ShareCfg {
            enabled: true,
            entries: vec![entry("notes", path)],
            ..phux_config::ShareCfg::default()
        }
    }

    #[test]
    fn disabled_share_is_unavailable() {
        let cfg = phux_config::ShareCfg {
            enabled: false,
            ..phux_config::ShareCfg::default()
        };
        let result = handle(
            &cfg,
            std::path::Path::new("/tmp"),
            "notes",
            ShareRequest::Ls {
                prefix: String::new(),
            },
            "test",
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
        let cfg = cfg(&root);
        let write = |data: &[u8], end: bool| {
            handle(
                &cfg,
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
                "staged-chunk",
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

    #[test]
    fn a_hub_with_no_entries_exposes_nothing_and_writes_nothing() {
        let dir = std::env::temp_dir().join(format!(
            "phux-share-empty-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let state = dir.join("state");
        let cfg = phux_config::ShareCfg::default();
        let ls = handle(
            &cfg,
            &state,
            "notes",
            ShareRequest::Ls {
                prefix: String::new(),
            },
            "empty",
        );
        let CommandResult::OkWith(phux_protocol::wire::frame::CommandValue::Json(text)) = ls else {
            panic!("{ls:?}");
        };
        let answer: phux_protocol::share::ShareAnswer = serde_json::from_str(&text).unwrap();
        assert!(matches!(
            answer,
            phux_protocol::share::ShareAnswer::Ls { entries, .. } if entries.is_empty()
        ));
        for request in [
            ShareRequest::Read {
                path: "note".to_owned(),
                offset: 0,
                max: 1,
            },
            ShareRequest::Write {
                path: "note".to_owned(),
                if_absent: false,
                idempotency_key: None,
                offset: 0,
                data: b"x".to_vec(),
                end: true,
            },
            ShareRequest::Rm {
                path: "note".to_owned(),
            },
            ShareRequest::Restore {
                path: "note".to_owned(),
            },
        ] {
            let result = handle(&cfg, &state, "notes", request, "empty");
            let CommandResult::OkWith(phux_protocol::wire::frame::CommandValue::Json(text)) =
                result
            else {
                panic!("{result:?}");
            };
            assert!(text.contains("not_found"), "{text}");
        }
        assert!(
            !state.join("share").exists(),
            "an empty hub must not create a store directory or a database"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
