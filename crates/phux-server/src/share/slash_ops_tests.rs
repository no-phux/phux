//! A trailing slash on an exclude is the name, for every mutating op.

use phux_protocol::share::{ShareAnswer, ShareCode, ShareRequest};
use phux_protocol::wire::frame::{CommandResult, CommandValue};

struct Fix {
    root: std::path::PathBuf,
    state: std::path::PathBuf,
    cfg: phux_config::ShareCfg,
    _scratch: tempfile::TempDir,
}

impl Fix {
    fn parsed() -> Self {
        let scratch = crate::test_support::share_test_scratch();
        let dir = scratch.path();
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
            cfg,
            _scratch: scratch,
        }
    }

    fn run(&self, request: ShareRequest) -> ShareAnswer {
        match super::handle(&self.cfg, &self.state, "notes", request, "slash") {
            CommandResult::OkWith(CommandValue::Json(text)) => serde_json::from_str(&text).unwrap(),
            other => panic!("{other:?}"),
        }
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
