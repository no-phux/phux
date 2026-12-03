//! A bad `[share] excludes` entry refuses the share channel and leaves the
//! rest of the process alone. Parse stays lenient.

use std::sync::atomic::{AtomicU64, Ordering};

use phux_protocol::share::ShareRequest;
use phux_protocol::wire::frame::{CommandResult, ErrorCode};

static N: AtomicU64 = AtomicU64::new(0);

struct Fix {
    dir: std::path::PathBuf,
    root: std::path::PathBuf,
    state: std::path::PathBuf,
    cfg: phux_config::ShareCfg,
}

impl Fix {
    fn new(excludes: Vec<String>) -> Self {
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("phux-share-fault-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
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
            excludes,
            ..phux_config::ShareCfg::default()
        };
        Self {
            state: dir.join("state"),
            root,
            dir,
            cfg,
        }
    }

    fn read(&self, path: &str) -> CommandResult {
        if let Some(parent) = std::path::Path::new(path).parent() {
            std::fs::create_dir_all(self.root.join(parent)).unwrap();
        }
        std::fs::write(self.root.join(path), b"secret").unwrap();
        super::handle(
            &self.cfg,
            &self.state,
            "notes",
            ShareRequest::Read {
                path: path.to_owned(),
                offset: 0,
                max: 64,
            },
            "fault",
        )
    }
}

impl Drop for Fix {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn refused(entry: &str, fix_words: &[&str]) {
    let fix = Fix::new(vec![entry.to_owned()]);
    match fix.read("keep.txt") {
        CommandResult::Error { code, message } => {
            assert_eq!(code, ErrorCode::Unavailable, "{message}");
            assert!(
                message.contains(&format!("{entry:?}")) || message.contains(entry),
                "entry missing from {message}"
            );
            for word in fix_words {
                assert!(message.contains(word), "{word} missing from {message}");
            }
        }
        other => panic!("share served {entry:?}: {other:?}"),
    }
}

#[test]
fn an_interior_slash_exclude_refuses_the_share() {
    refused("secret/a", &["slash", "one component"]);
}

#[test]
fn a_dot_slash_exclude_refuses_the_share() {
    refused("./secret", &["./", "dot-slash"]);
}

#[test]
fn a_leading_slash_exclude_refuses_the_share() {
    refused("/secret", &["leading slash"]);
}

#[test]
fn a_backslash_exclude_refuses_the_share() {
    refused("secret\\a", &["backslash"]);
}

#[test]
fn an_empty_exclude_refuses_the_share() {
    refused("", &["empty", "remove"]);
}

#[test]
fn a_whitespace_exclude_refuses_the_share() {
    refused("   ", &["empty", "remove"]);
}

#[test]
fn a_lone_slash_or_empty_entry_does_not_drop_the_defaults() {
    for entry in ["/", ""] {
        let parsed = phux_config::parse_str(
            &format!("[share]\nexcludes = [{entry:?}]\n"),
            std::path::Path::new("config.toml"),
        )
        .expect("config still parses");
        assert_ne!(
            parsed.share.excludes,
            Vec::<String>::new(),
            "{entry:?} became the exclude-nothing list"
        );
        let fix = Fix::new(vec![entry.to_owned()]);
        match fix.read(".env") {
            CommandResult::Error { message, .. } => {
                assert!(
                    message.contains("empty") || message.contains("leading slash"),
                    "{entry:?} missing from {message}"
                );
            }
            CommandResult::OkWith(phux_protocol::wire::frame::CommandValue::Json(text)) => {
                let answer: phux_protocol::share::ShareAnswer =
                    serde_json::from_str(&text).unwrap();
                assert!(
                    matches!(
                        answer,
                        phux_protocol::share::ShareAnswer::Error {
                            code: phux_protocol::share::ShareCode::Forbidden,
                            ..
                        }
                    ),
                    "default exclude .env was served for {entry:?}: {answer:?}"
                );
            }
            other => panic!("default exclude .env was served for {entry:?}: {other:?}"),
        }
    }
}

#[test]
fn a_bad_exclude_parses_and_only_the_share_refuses() {
    let parsed = phux_config::parse_str(
        "[share]\nenabled = true\nexcludes = [\"a/b\"]\n",
        std::path::Path::new("config.toml"),
    )
    .expect("config still parses");
    assert!(parsed.share.enabled);
    assert_eq!(parsed.share.excludes, ["a/b"]);
    let fix = Fix::new(parsed.share.excludes);
    match fix.read("keep.txt") {
        CommandResult::Error { code, message } => {
            assert_eq!(code, ErrorCode::Unavailable, "{message}");
            assert!(message.contains("a/b"), "{message}");
        }
        other => panic!("share served a/b: {other:?}"),
    }
}

#[test]
fn a_dot_entry_refuses_the_share() {
    refused(".", &["not a file name"]);
}

#[test]
fn a_dot_dot_entry_refuses_the_share() {
    refused("..", &["not a file name"]);
}

#[test]
fn leading_whitespace_refuses_the_share() {
    refused(" secret", &["leading whitespace"]);
}

#[test]
fn a_bad_exclude_leaves_the_store_untouched() {
    let fix = Fix::new(Vec::new());
    let database = fix.state.join("share").join("notes.db");
    std::fs::create_dir_all(database.parent().unwrap()).unwrap();
    let mut store = super::store::ShareStore::open(&fix.root, &database).unwrap();
    let limit = store.file_limit;
    let excludes = store.excludes.clone();
    let mut cfg = fix.cfg.clone();
    cfg.max_file_bytes = 1;
    cfg.excludes = vec!["a/b".to_owned()];
    let message = store.set_limits(&cfg).expect_err("bad exclude applied");
    assert!(message.contains("a/b"), "{message}");
    assert_eq!(store.file_limit, limit);
    assert_eq!(store.excludes, excludes);
}

#[test]
fn open_and_read_names_the_bad_exclude() {
    let fix = Fix::new(vec!["a/b".to_owned()]);
    match super::open_and_read(
        None,
        &fix.cfg,
        &fix.state,
        "notes",
        super::journal::FeedLens::owner(),
        0,
        10,
    ) {
        Err(super::OpenFail::Unavailable(message)) => {
            assert!(message.contains("a/b"), "{message}");
        }
        Err(super::OpenFail::Share(code)) => panic!("bare share code {code:?}"),
        Ok(_) => panic!("open succeeded"),
    }
}

#[test]
fn parsed_slash_empty_and_whitespace_still_fault_and_keep_defaults() {
    for raw in ["/", "", "   ", "\t"] {
        let text = format!("[share]\nexcludes = [{raw:?}]\n");
        let excludes = phux_config::parse_str(&text, std::path::Path::new("config.toml"))
            .expect("config still parses")
            .share
            .excludes;
        assert_eq!(excludes.len(), 1, "{raw:?} was dropped: {excludes:?}");
        assert!(excludes[0].trim().is_empty(), "{raw:?} -> {excludes:?}");
        let fix = Fix::new(excludes);
        match fix.read(".env") {
            CommandResult::Error { code, message } => {
                assert_eq!(code, ErrorCode::Unavailable, "{message}");
                assert!(
                    message.contains("empty") || message.contains("leading slash"),
                    "{raw:?} missing from {message}"
                );
            }
            other => panic!("defaults dropped for {raw:?}: {other:?}"),
        }
    }
}

#[test]
fn a_slash_or_empty_entry_still_faults_after_the_parse_trim() {
    for raw in ["/", ""] {
        let kept = vec![raw.trim_end_matches('/').to_owned()];
        assert_eq!(kept.len(), 1, "{raw:?} was dropped: {kept:?}");
        assert!(kept[0].is_empty(), "{raw:?} -> {kept:?}");
        let fix = Fix::new(kept);
        match fix.read(".env") {
            CommandResult::Error { code, message } => {
                assert_eq!(code, ErrorCode::Unavailable, "{message}");
                assert!(
                    message.contains("empty") || message.contains("leading slash"),
                    "{raw:?} missing from {message}"
                );
            }
            other => panic!("defaults dropped for {raw:?}: {other:?}"),
        }
    }
}

#[test]
fn a_trailing_slash_exclude_still_hides_the_name() {
    let fix = Fix::new(vec!["secret/".to_owned()]);
    match fix.read("secret/a/b") {
        CommandResult::OkWith(phux_protocol::wire::frame::CommandValue::Json(text)) => {
            let answer: phux_protocol::share::ShareAnswer = serde_json::from_str(&text).unwrap();
            assert!(
                matches!(
                    answer,
                    phux_protocol::share::ShareAnswer::Error {
                        code: phux_protocol::share::ShareCode::Forbidden,
                        ..
                    }
                ),
                "{answer:?}"
            );
        }
        other => panic!("trailing slash refused the channel: {other:?}"),
    }
}
