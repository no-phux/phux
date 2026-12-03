//! A trailing slash on an exclude is the name, for every mutating op.

use std::sync::atomic::{AtomicU64, Ordering};

use phux_protocol::share::{ShareAnswer, ShareCode, ShareRequest};
use phux_protocol::wire::frame::{CommandResult, CommandValue};

static N: AtomicU64 = AtomicU64::new(0);

struct Fix {
    dir: std::path::PathBuf,
    root: std::path::PathBuf,
    state: std::path::PathBuf,
    cfg: phux_config::ShareCfg,
}

impl Fix {
    fn parsed() -> Self {
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("phux-share-slash-op-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("notes");
        std::fs::create_dir_all(root.join("secret/a")).unwrap();
        std::fs::write(root.join("secret/a/b"), b"hidden").unwrap();
        let root = root.canonicalize().unwrap();
        let text = format!(
            "[share]\nenabled = true\nexcludes = [\"secret/\"]\n\n[[share.entries]]\nname = \"notes\"\npath = \"{}\"\n",
            root.display()
        );
        let cfg = phux_config::parse_str(&text, std::path::Path::new("config.toml"))
            .expect("share config")
            .share;
        Self {
            state: dir.join("state"),
            root,
            dir,
            cfg,
        }
    }

    fn run(&self, request: ShareRequest) -> ShareAnswer {
        match super::handle(&self.cfg, &self.state, "notes", request, "slash") {
            CommandResult::OkWith(CommandValue::Json(text)) => serde_json::from_str(&text).unwrap(),
            other => panic!("{other:?}"),
        }
    }
}

impl Drop for Fix {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn assert_forbidden(answer: &ShareAnswer, op: &str) {
    assert!(
        matches!(
            answer,
            ShareAnswer::Error {
                code: ShareCode::Forbidden,
                ..
            }
        ),
        "{op} {answer:?}"
    );
}

#[test]
fn a_trailing_slash_exclude_refuses_write() {
    let fix = Fix::parsed();
    assert_forbidden(
        &fix.run(ShareRequest::Write {
            path: "secret/a/b".to_owned(),
            if_absent: false,
            idempotency_key: None,
            upload_id: None,
            offset: 0,
            data: b"nope".to_vec(),
            end: true,
            base_rev: None,
        }),
        "write",
    );
}

#[test]
fn a_trailing_slash_exclude_refuses_edit() {
    let fix = Fix::parsed();
    assert_forbidden(
        &fix.run(ShareRequest::Edit {
            path: "secret/a/b".to_owned(),
            old: b"hidden".to_vec(),
            new: b"nope".to_vec(),
            base_rev: None,
        }),
        "edit",
    );
}

#[test]
fn a_trailing_slash_exclude_refuses_rm() {
    let fix = Fix::parsed();
    assert_forbidden(
        &fix.run(ShareRequest::Rm {
            path: "secret/a/b".to_owned(),
            base_rev: None,
        }),
        "rm",
    );
}

#[test]
fn a_trailing_slash_exclude_refuses_mv() {
    let fix = Fix::parsed();
    std::fs::write(fix.root.join("keep.txt"), b"public").unwrap();
    assert_forbidden(
        &fix.run(ShareRequest::Mv {
            from: "keep.txt".to_owned(),
            to: "secret/a/b".to_owned(),
            from_rev: None,
            to_rev: None,
        }),
        "mv",
    );
}

#[test]
fn a_trailing_slash_exclude_refuses_restore() {
    let fix = Fix::parsed();
    assert_forbidden(
        &fix.run(ShareRequest::Restore {
            path: "secret/a/gone".to_owned(),
        }),
        "restore",
    );
}
