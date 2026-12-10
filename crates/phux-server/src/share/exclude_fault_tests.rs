//! A bad `[share] excludes` entry refuses the share channel and leaves the
//! rest of the process alone. Parse stays lenient.

use phux_protocol::wire::frame::{CommandResult, ErrorCode};

use super::test_fix::{Fix, read};

/// A share whose exclude list is exactly `excludes`.
fn excluding(excludes: Vec<String>) -> Fix {
    let mut fix = Fix::new();
    fix.cfg.excludes = excludes;
    fix
}

/// Plants a file at `path` and reads it back through the share.
fn plant_and_read(fix: &Fix, path: &str) -> CommandResult {
    if let Some(parent) = std::path::Path::new(path).parent() {
        std::fs::create_dir_all(fix.root.join(parent)).unwrap();
    }
    std::fs::write(fix.root.join(path), b"secret").unwrap();
    fix.handle(read(path))
}

/// The share is unavailable with a message naming `entry` and `fix_words`.
fn refused(entry: &str, fix_words: &[&str]) {
    let fix = excluding(vec![entry.to_owned()]);
    match plant_and_read(&fix, "keep.txt") {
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
fn every_malformed_exclude_refuses_the_share_with_a_fix() {
    let cases: [(&str, &[&str]); 9] = [
        ("secret/a", &["slash", "one component"]),
        ("./secret", &["./", "dot-slash"]),
        ("/secret", &["leading slash"]),
        ("secret\\a", &["backslash"]),
        ("", &["empty", "remove"]),
        ("   ", &["empty", "remove"]),
        (".", &["not a file name"]),
        ("..", &["not a file name"]),
        (" secret", &["leading whitespace"]),
    ];
    for (entry, fix_words) in cases {
        refused(entry, fix_words);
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
    let fix = excluding(parsed.share.excludes);
    match plant_and_read(&fix, "keep.txt") {
        CommandResult::Error { code, message } => {
            assert_eq!(code, ErrorCode::Unavailable, "{message}");
            assert!(message.contains("a/b"), "{message}");
        }
        other => panic!("share served a/b: {other:?}"),
    }
}

#[test]
fn a_bad_exclude_leaves_the_store_untouched() {
    let fix = Fix::new();
    let database = fix.state.join("share").join("notes.db");
    std::fs::create_dir_all(database.parent().unwrap()).unwrap();
    let mut store = super::store::ShareStore::open(&fix.root, &database).unwrap();
    let limit = store.file_limit;
    let excludes = store.excludes.clone();
    let mut cfg = fix.cfg;
    cfg.max_file_bytes = 1;
    cfg.excludes = vec!["a/b".to_owned()];
    let message = store.set_limits(&cfg).expect_err("bad exclude applied");
    assert!(message.contains("a/b"), "{message}");
    assert_eq!(store.file_limit, limit);
    assert_eq!(store.excludes, excludes);
}

#[test]
fn open_and_read_names_the_bad_exclude() {
    let fix = excluding(vec!["a/b".to_owned()]);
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

/// A lone slash, an empty entry, or whitespace survives the parse as one
/// blank entry (the defaults are not dropped) and still faults the share.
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
        let fix = excluding(excludes);
        match plant_and_read(&fix, ".env") {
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
