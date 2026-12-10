//! Shared share-test fixture: one read-write share named `notes` in a
//! private scratch directory, plus request builders.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::sync::atomic::{AtomicU64, Ordering};

use phux_protocol::share::{ShareAnswer, ShareCode, ShareRequest};
use phux_protocol::wire::frame::{CommandResult, CommandValue};

static N: AtomicU64 = AtomicU64::new(0);

pub(crate) struct Fix {
    pub(super) root: std::path::PathBuf,
    pub(super) state: std::path::PathBuf,
    pub(super) cfg: phux_config::ShareCfg,
    pub(super) cred: String,
    _scratch: tempfile::TempDir,
}

impl Fix {
    pub(super) fn new() -> Self {
        let n = N.fetch_add(1, Ordering::Relaxed);
        let scratch = crate::test_support::share_test_scratch();
        let dir = scratch.path();
        let root = dir.join("notes");
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let cfg = phux_config::ShareCfg {
            enabled: true,
            entries: vec![phux_config::ShareEntry {
                name: "notes".to_owned(),
                path: root.display().to_string(),
                joined: phux_config::JoinedAccess::Rw,
                exclude: Vec::new(),
            }],
            ..phux_config::ShareCfg::default()
        };
        Self {
            state: dir.join("state"),
            cred: format!("cred-{n}"),
            root,
            cfg,
            _scratch: scratch,
        }
    }

    /// The raw command result of `request` against the `notes` share.
    pub(super) fn handle(&self, request: ShareRequest) -> CommandResult {
        super::handle(&self.cfg, &self.state, "notes", request, &self.cred)
    }

    pub(super) fn run(&self, request: ShareRequest) -> ShareAnswer {
        answer(self.handle(request))
    }

    /// The decoded answer of `request` made as `actor`.
    pub(super) fn run_as(&self, actor: &str, request: ShareRequest) -> ShareAnswer {
        answer(super::handle(
            &self.cfg,
            &self.state,
            "notes",
            request,
            actor,
        ))
    }
}

/// The decoded share answer of a successful command.
pub(crate) fn answer(result: CommandResult) -> ShareAnswer {
    match result {
        CommandResult::OkWith(CommandValue::Json(text)) => serde_json::from_str(&text).unwrap(),
        other => panic!("{other:?}"),
    }
}

pub(crate) fn error_code(answer: &ShareAnswer) -> Option<ShareCode> {
    match answer {
        ShareAnswer::Error { code, .. } => Some(*code),
        _ => None,
    }
}

/// A one-shot write of `data` to `path`.
pub(crate) fn write(path: &str, data: &[u8]) -> ShareRequest {
    chunk(path, None, 0, data, true)
}

/// One chunk of a write, staged under `id` when one is given.
pub(crate) fn chunk(
    path: &str,
    id: Option<&str>,
    offset: u64,
    data: &[u8],
    end: bool,
) -> ShareRequest {
    ShareRequest::Write {
        path: path.to_owned(),
        if_absent: false,
        idempotency_key: None,
        upload_id: id.map(str::to_owned),
        base_rev: None,
        offset,
        data: data.to_vec(),
        end,
    }
}

pub(crate) fn edit(path: &str, old: &[u8], new: &[u8]) -> ShareRequest {
    ShareRequest::Edit {
        path: path.to_owned(),
        old: old.to_vec(),
        new: new.to_vec(),
        base_rev: None,
    }
}

pub(crate) fn changes(after: u64, wait_secs: u64, limit: u32) -> ShareRequest {
    ShareRequest::Changes {
        after,
        wait_secs,
        limit,
    }
}

pub(crate) fn read(path: &str) -> ShareRequest {
    ShareRequest::Read {
        path: path.to_owned(),
        offset: 0,
        max: 64,
    }
}

pub(crate) fn ls(prefix: &str) -> ShareRequest {
    ShareRequest::Ls {
        prefix: prefix.to_owned(),
    }
}

pub(crate) fn is_forbidden(answer: &ShareAnswer) -> bool {
    error_code(answer) == Some(ShareCode::Forbidden)
}
